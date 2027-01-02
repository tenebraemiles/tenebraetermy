//! Builds a frame's GPU geometry (instanced quads) from the terminal state.
//!
//! Everything here runs on the CPU; the Qt RHI renderer (`terminalview.cpp`) uploads the
//! resulting instance buffer and glyph pixels and draws them in a single instanced draw call.

// The caches' keys are our own (not attacker-controlled), so a fast hasher is safe.
use rustc_hash::FxHashMap as HashMap;

use alacritty_terminal::Term;
use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Direction, Line, Point};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Rgb};

use crate::atlas::{Atlas, AtlasFull};
use crate::boxdraw;
use crate::colors::{self, Palette};
use cosmic_text::CacheKey;

use crate::font::{CellMetrics, FontStyle, FontSystemGuard, Fonts, ShapedGlyph};

/// Encoded as UNormByte (0 -> 0.0, 128 -> ~0.5, 255 -> 1.0) in the shader.
const KIND_RECT: u8 = 0;
const KIND_MASK: u8 = 128;
const KIND_COLOR: u8 = 255;

/// Extra lines searched above and below the viewport, so matches that start off-screen (and wrap
/// into view) are still highlighted.
const SEARCH_MARGIN_LINES: i32 = 50;
/// Upper bound on highlighted matches per frame (e.g. a pattern matching every character).
const MAX_VISIBLE_MATCHES: usize = 10_000;

/// Exact conversion of an integer in `0..=2048` to IEEE 754 binary16 bits (for `Half4` UV attributes).
#[inline]
fn u16_to_f16(v: u16) -> u16 {
    if v == 0 {
        return 0;
    }
    let exp = 15 - v.leading_zeros() as u16;
    let mantissa = if exp <= 10 {
        (v << (10 - exp)) & 0x03ff
    } else {
        (v >> (exp - 10)) & 0x03ff
    };
    ((exp + 15) << 10) | mantissa
}

/// One quad (32 bytes, 16-byte aligned). Must match the vertex layout in `terminalview.cpp` and
/// `shaders/terminal.vert`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Instance {
    pos: [f32; 2],
    size: [f32; 2],
    /// `[uv_x, uv_y, uv_w, uv_h]` encoded as IEEE 754 binary16.
    uv_rect: [u16; 4],
    color: [u8; 4],
    kind: u8,
    _pad: [u8; 3],
}

const _: () = assert!(size_of::<Instance>() == 32);

impl Instance {
    #[inline]
    fn rect(x: f32, y: f32, w: f32, h: f32, color: Rgb) -> Self {
        Self::rect_alpha(x, y, w, h, color, 255)
    }

    #[inline]
    fn rect_alpha(x: f32, y: f32, w: f32, h: f32, color: Rgb, alpha: u8) -> Self {
        Self {
            pos: [x, y],
            size: [w, h],
            uv_rect: [0; 4],
            color: colors::to_rgba8(color, alpha),
            kind: KIND_RECT,
            _pad: [0; 3],
        }
    }
}

/// How to draw a frame, beyond the terminal contents.
pub(crate) struct FrameOptions<'a> {
    /// Whether the view has keyboard focus (unfocused views show a hollow cursor).
    pub focused: bool,
    /// Space around the grid, in device pixels.
    pub padding: f32,
    /// False during the "off" phase of a blinking cursor.
    pub cursor_visible: bool,
    /// With an active search, every match near the viewport is highlighted...
    pub search: Option<&'a mut RegexSearch>,
    /// ...and the current match stands out.
    pub search_focus: Option<&'a Match>,
    /// The link under the mouse pointer (first and last cell), drawn underlined.
    pub link: Option<(Point, Point)>,
}

pub(crate) struct FrameBuilder {
    pub fonts: Fonts,
    pub atlas: Atlas,
    pub clear_color: Rgb,
    /// Monotonic counter incremented whenever `instances` changes, so the C++ renderer skips
    /// copying and re-uploading unchanged vertex buffers.
    pub generation: u64,
    /// Final instance list: backgrounds, then glyphs, then decorations, then cursor.
    /// While building it holds just the backgrounds; glyphs, overlays and cursor are appended when done.
    pub instances: Vec<Instance>,
    glyphs: Vec<Instance>,
    overlays: Vec<Instance>,
    /// Instance count before the trailing cursor overlay instances (`instances[cursor_base_len..]`).
    cursor_base_len: usize,
    /// Cached cursor overlay instances for O(1) blink toggling.
    cursor_instances: Vec<Instance>,
    /// True when toggling cursor visibility only adds/removes `cursor_instances` at the tail of
    /// `instances` (Beam, Underline, HollowBlock, Hidden, or Block over an empty space cell).
    cursor_fast_toggle: bool,
    /// Whether `cursor_instances` are currently appended to `instances`.
    cursor_shown: bool,
    /// The current cell's glyphs, placed: atlas key and whole-pixel position (reused buffer).
    placed: Vec<(CacheKey, i32, i32)>,
    /// Search matches intersecting the viewport, in grid order.
    matches: Vec<Match>,
    /// Draw ligatures (for fonts that have them, e.g. Fira Code): runs of symbols are shaped
    /// together.
    pub ligatures: bool,
    /// Scratch buffer for scanning symbol runs without allocating per punctuation character.
    ligature_run: String,
    /// Flat backing storage for this frame's ligature glyphs, indexed by `ligature_cells`.
    ligature_glyphs: Vec<(ShapedGlyph, f32)>,
    /// `(row, col) -> (start, len)` slice into `ligature_glyphs` (avoids per-cell `Vec` clones).
    ligature_cells: HashMap<(i32, usize), (u32, u32)>,
}

impl FrameBuilder {
    pub(crate) fn new(family: &str, font_px: f32) -> Self {
        Self {
            fonts: Fonts::new(family, font_px),
            atlas: Atlas::default(),
            clear_color: colors::BACKGROUND,
            generation: 0,
            instances: Vec::new(),
            glyphs: Vec::new(),
            overlays: Vec::new(),
            cursor_base_len: 0,
            cursor_instances: Vec::new(),
            cursor_fast_toggle: false,
            cursor_shown: false,
            placed: Vec::new(),
            matches: Vec::new(),
            ligatures: false,
            ligature_run: String::new(),
            ligature_glyphs: Vec::new(),
            ligature_cells: HashMap::default(),
        }
    }

    pub(crate) fn cell(&self) -> CellMetrics {
        self.fonts.metrics
    }

    pub(crate) fn set_font_size(&mut self, px: f32) {
        self.fonts.set_size(px);
        self.atlas.clear_and_shrink();
    }

    pub(crate) fn set_line_spacing(&mut self, px: f32) {
        self.fonts.set_line_spacing(px);
    }

    /// Change font family and pixel size. Returns true if either changed.
    pub(crate) fn set_font(&mut self, family: &str, px: f32) -> bool {
        if self.fonts.set_font(family, px) {
            self.atlas.clear_and_shrink();
            true
        } else {
            false
        }
    }

    /// Release CPU frame buffers and atlas caches when a tab is hidden.
    pub(crate) fn release_transient_memory(&mut self) {
        self.instances = Vec::new();
        self.glyphs = Vec::new();
        self.overlays = Vec::new();
        self.cursor_base_len = 0;
        self.cursor_instances = Vec::new();
        self.cursor_fast_toggle = false;
        self.cursor_shown = false;
        self.placed = Vec::new();
        self.matches = Vec::new();
        self.ligature_run = String::new();
        self.ligature_glyphs = Vec::new();
        self.ligature_cells = HashMap::default();
        self.atlas.clear_and_shrink();
        self.fonts.shrink_caches();
        self.generation = self.generation.wrapping_add(1).max(1);
    }

    /// O(1) cursor blink update without locking `Term` or walking the grid.
    /// Returns `false` when a full `build()` is required (e.g. a filled block cursor over text).
    pub(crate) fn toggle_cursor(&mut self, visible: bool) -> bool {
        if !self.cursor_fast_toggle {
            return false;
        }
        self.atlas.clear_uploads();
        if visible == self.cursor_shown {
            return true;
        }
        self.instances.truncate(self.cursor_base_len);
        if visible {
            self.instances.extend_from_slice(&self.cursor_instances);
        }
        self.cursor_shown = visible;
        self.generation = self.generation.wrapping_add(1).max(1);
        true
    }

    /// Raw bytes of the instance list, for upload to a GPU vertex buffer.
    pub(crate) fn instance_bytes(&self) -> &[u8] {
        // SAFETY: Instance is repr(C) with all fields (including `_pad`) initialized.
        unsafe {
            std::slice::from_raw_parts(
                self.instances.as_ptr().cast(),
                size_of_val(self.instances.as_slice()),
            )
        }
    }

    /// Build the frame from the terminal state. Call while holding the term lock.
    pub(crate) fn build<T: EventListener>(
        &mut self,
        term: &Term<T>,
        palette: &Palette,
        options: FrameOptions<'_>,
    ) {
        let FrameOptions {
            focused,
            padding,
            cursor_visible,
            search,
            search_focus,
            link,
        } = options;
        self.atlas.clear_uploads();
        self.find_visible_matches(term, search);
        // Take `matches` out once for the duration of `build()` and always restore it afterward,
        // so an AtlasFull retry never loses search highlights.
        let matches = std::mem::take(&mut self.matches);
        let mut system_guard: Option<FontSystemGuard> = None;

        // Up to 2 retries in case both the mask atlas and the color atlas overflow on one frame.
        for attempt in 0..3 {
            match self.build_inner(
                term,
                palette,
                focused,
                padding,
                &matches,
                search_focus,
                cursor_visible,
                link,
                &mut system_guard,
            ) {
                Ok(()) => break,
                Err(which) if attempt < 2 => {
                    self.atlas.grow_or_clear(which);
                }
                Err(_) => {
                    log::warn!("glyph atlas too small for current frame");
                    break;
                }
            }
        }
        drop(system_guard);
        self.matches = matches;
        self.instances.extend_from_slice(&self.glyphs);
        self.instances.extend_from_slice(&self.overlays);
        self.cursor_base_len = self.instances.len();
        if self.cursor_shown {
            self.instances.extend_from_slice(&self.cursor_instances);
        }
        self.generation = self.generation.wrapping_add(1).max(1);
    }

    /// With ligatures on: find runs of two or more ASCII symbols in the visible rows with identical
    /// visual attributes (style, colors, cursor/selection/search state) and record their glyphs.
    #[allow(clippy::too_many_arguments)]
    fn find_ligatures<T>(
        &mut self,
        term: &Term<T>,
        offset: i32,
        cursor_point: Point,
        block_cursor_active: bool,
        selection: Option<alacritty_terminal::selection::SelectionRange>,
        matches: &[Match],
        focus: Option<&Match>,
        system_guard: &mut Option<FontSystemGuard>,
    ) {
        self.ligature_cells.clear();
        self.ligature_glyphs.clear();
        if !self.ligatures {
            return;
        }
        let grid = term.grid();
        let columns = grid.columns();
        let mut next_match = 0usize;

        for row in 0..grid.screen_lines() as i32 {
            let line_idx = Line(row - offset);
            let line = &grid[line_idx];
            let mut col = 0;
            while col < columns {
                let point = Point::new(line_idx, Column(col));
                while next_match < matches.len() && *matches[next_match].end() < point {
                    next_match += 1;
                }

                let cell_key = |c: usize, nm: usize| {
                    let cell = &line[Column(c)];
                    if !cell.c.is_ascii_punctuation()
                        || cell.zerowidth().is_some()
                        || cell.flags.intersects(Flags::WIDE_CHAR | Flags::HIDDEN)
                    {
                        return None;
                    }
                    let pt = Point::new(line_idx, Column(c));
                    // Break ligature runs at block cursor so the cursor never hides/recolors
                    // neighboring cells of a multi-cell ligature.
                    if block_cursor_active && pt == cursor_point {
                        return None;
                    }
                    let in_sel = selection.is_some_and(|s| s.contains(pt));
                    let mut m_idx = nm;
                    while m_idx < matches.len() && *matches[m_idx].end() < pt {
                        m_idx += 1;
                    }
                    let in_match = m_idx < matches.len() && *matches[m_idx].start() <= pt;
                    let in_focus = focus.is_some_and(|f| f.contains(&pt));
                    let style = FontStyle::new(
                        cell.flags.contains(Flags::BOLD),
                        cell.flags.contains(Flags::ITALIC),
                    );
                    let attrs = cell.flags & (Flags::DIM | Flags::INVERSE);
                    Some((style, cell.fg, cell.bg, attrs, in_sel, in_match, in_focus))
                };

                let Some(key) = cell_key(col, next_match) else {
                    col += 1;
                    continue;
                };
                // Fast check: skip single isolated punctuation characters without touching `ligature_run`.
                if col + 1 >= columns || cell_key(col + 1, next_match) != Some(key) {
                    col += 1;
                    continue;
                }

                let start = col;
                self.ligature_run.clear();
                while col < columns && cell_key(col, next_match) == Some(key) {
                    self.ligature_run.push(line[Column(col)].c);
                    col += 1;
                }

                let style = key.0;
                // Temporarily swap out `ligature_run` so we can borrow `self.fonts` mutably.
                let run = std::mem::take(&mut self.ligature_run);
                if let Some(cells) = self.fonts.ligatures(&run, style, system_guard) {
                    for (i, glyphs) in cells.iter().enumerate() {
                        let base = self.ligature_glyphs.len() as u32;
                        self.ligature_glyphs.extend_from_slice(glyphs);
                        let len = glyphs.len() as u32;
                        self.ligature_cells.insert((row, start + i), (base, len));
                    }
                }
                self.ligature_run = run;
            }
        }
    }

    fn find_visible_matches<T>(&mut self, term: &Term<T>, search: Option<&mut RegexSearch>) {
        self.matches.clear();
        let Some(regex) = search else { return };
        let offset = term.grid().display_offset() as i32;
        let lines = term.screen_lines() as i32;
        let view_start = Point::new(Line(-offset), Column(0));
        let view_end = Point::new(Line(lines - 1 - offset), term.last_column());
        let top = Line(-offset - SEARCH_MARGIN_LINES).max(term.topmost_line());
        let bottom = Line(lines - 1 - offset + SEARCH_MARGIN_LINES).min(term.bottommost_line());
        let start = Point::new(top, Column(0));
        let end = Point::new(bottom, term.last_column());
        // Filter to matches that actually overlap the viewport before applying `MAX_VISIBLE_MATCHES`
        // so dense off-screen matches in the top margin can never starve visible highlights.
        self.matches.extend(
            RegexIter::new(start, end, Direction::Right, term, regex)
                .filter(|m| *m.end() >= view_start && *m.start() <= view_end)
                .take(MAX_VISIBLE_MATCHES),
        );
    }

    // The options of `FrameOptions`, unpacked (the search state is used before this).
    #[allow(clippy::too_many_arguments)]
    fn build_inner<T: EventListener>(
        &mut self,
        term: &Term<T>,
        palette: &Palette,
        focused: bool,
        pad: f32,
        matches: &[Match],
        focus: Option<&Match>,
        cursor_visible: bool,
        link: Option<(Point, Point)>,
        system_guard: &mut Option<FontSystemGuard>,
    ) -> Result<(), AtlasFull> {
        self.instances.clear();
        self.glyphs.clear();
        self.overlays.clear();
        self.cursor_instances.clear();
        self.cursor_fast_toggle = false;
        self.cursor_shown = false;

        let m = self.fonts.metrics;
        let max_color_px = (m.height * 1.5).ceil().max(32.0) as u32;
        let content = term.renderable_content();
        let overrides = content.colors;
        let offset = content.display_offset as i32;
        let screen_lines = term.grid().screen_lines() as i32;
        let actual_cursor_shape = content.cursor.shape;
        let mut cursor = content.cursor;
        // The "off" phase of a blinking cursor.
        if !cursor_visible {
            cursor.shape = CursorShape::Hidden;
        }
        let cursor_row = cursor.point.line.0 + offset;
        let cursor_col = cursor.point.column.0;
        let selection = content.selection;
        let cursor_on_screen =
            actual_cursor_shape != CursorShape::Hidden && (0..screen_lines).contains(&cursor_row);
        let drawn_cursor_shape = if !cursor_on_screen {
            CursorShape::Hidden
        } else if focused {
            actual_cursor_shape
        } else {
            CursorShape::HollowBlock
        };
        // A filled block cursor sitting on an empty space cell (the common shell prompt case) can
        // be drawn as a trailing overlay quad so cursor blink toggles in O(1).
        let blank_block_cursor = drawn_cursor_shape == CursorShape::Block
            && selection.is_none()
            && {
                let cell = &term.grid()[cursor.point];
                cell.c == ' '
                    && cell.zerowidth().is_none()
                    && !cell.flags.intersects(
                        Flags::WIDE_CHAR
                            | Flags::WIDE_CHAR_SPACER
                            | Flags::ALL_UNDERLINES
                            | Flags::STRIKEOUT,
                    )
            };
        let block_cursor_active =
            drawn_cursor_shape == CursorShape::Block && cursor_visible && !blank_block_cursor;

        let default_bg = palette.indexed(overrides, NamedColor::Background as usize);
        let default_fg = palette.indexed(overrides, NamedColor::Foreground as usize);
        let cursor_color = palette.indexed(overrides, NamedColor::Cursor as usize);
        self.clear_color = default_bg;

        self.find_ligatures(
            term,
            offset,
            cursor.point,
            block_cursor_active,
            selection,
            matches,
            focus,
            system_guard,
        );

        let has_matches = !matches.is_empty();
        let has_focus = focus.is_some();
        let has_selection = selection.is_some();
        let has_link = link.is_some();
        let any_overlay = has_matches || has_focus || has_selection || has_link;

        let mut cursor_width = m.width;
        let mut next_match = 0usize;
        // Contiguous same-color background run on the current row: (row, start_x, end_x, color).
        let mut bg_run: Option<(i32, f32, f32, Rgb)> = None;
        let flush_bg = |run: &mut Option<(i32, f32, f32, Rgb)>, instances: &mut Vec<Instance>| {
            if let Some((r, x0, x1, color)) = run.take() {
                let y = pad + r as f32 * m.height;
                instances.push(Instance::rect(x0, y, x1 - x0, m.height, color));
            }
        };

        for indexed in content.display_iter {
            let cell = indexed.cell;
            let flags = cell.flags;
            if flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }

            let point = indexed.point;
            let row = point.line.0 + offset;
            let col = point.column.0;
            let is_cursor = row == cursor_row && col == cursor_col;

            let (in_match, is_focus, in_selection, in_link) = if any_overlay {
                let in_match = if has_matches {
                    while next_match < matches.len() && *matches[next_match].end() < point {
                        next_match += 1;
                    }
                    next_match < matches.len() && *matches[next_match].start() <= point
                } else {
                    false
                };
                let is_focus = has_focus && focus.is_some_and(|f| f.contains(&point));
                let in_selection = has_selection
                    && selection
                        .is_some_and(|s| s.contains_cell(&indexed, cursor.point, cursor.shape));
                let in_link =
                    has_link && link.is_some_and(|(start, end)| start <= point && point <= end);
                (in_match, is_focus, in_selection, in_link)
            } else {
                (false, false, false, false)
            };

            // Fast path for plain empty space cells (typically 60-90% of a terminal grid).
            if cell.c == ' '
                && cell.zerowidth().is_none()
                && flags.is_empty()
                && cell.bg == Color::Named(NamedColor::Background)
                && !is_cursor
                && !in_match
                && !is_focus
                && !in_selection
                && !in_link
            {
                flush_bg(&mut bg_run, &mut self.instances);
                continue;
            }

            let x = pad + col as f32 * m.width;
            let y = pad + row as f32 * m.height;
            let w = if flags.contains(Flags::WIDE_CHAR) {
                2.0 * m.width
            } else {
                m.width
            };

            let bold = flags.contains(Flags::BOLD);
            let italic = flags.contains(Flags::ITALIC);
            let mut fg = palette.resolve_fg(overrides, cell.fg, bold, flags.contains(Flags::DIM));
            let mut bg = palette.resolve(overrides, cell.bg);
            if flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }

            if is_focus {
                bg = colors::SEARCH_FOCUS_BG;
                fg = colors::SEARCH_FG;
            } else if in_match {
                bg = colors::SEARCH_MATCH_BG;
                fg = colors::SEARCH_FG;
            }

            if in_selection {
                bg = palette.selection();
            }

            if is_cursor {
                cursor_width = w;
                if block_cursor_active {
                    // Avoid invisible text when the cell background already equals cursor_color.
                    fg = if bg != cursor_color {
                        bg
                    } else if default_bg != cursor_color {
                        default_bg
                    } else {
                        default_fg
                    };
                    bg = cursor_color;
                }
            }

            if bg != default_bg {
                match bg_run {
                    Some((r, x0, x1, c)) if r == row && c == bg && (x - x1).abs() <= 0.01 => {
                        bg_run = Some((r, x0, x + w, c));
                    }
                    _ => {
                        flush_bg(&mut bg_run, &mut self.instances);
                        bg_run = Some((row, x, x + w, bg));
                    }
                }
            } else {
                flush_bg(&mut bg_run, &mut self.instances);
            }

            // Text decorations.
            if flags.intersects(Flags::ALL_UNDERLINES) {
                let color = cell
                    .underline_color()
                    .map_or(fg, |c| palette.resolve(overrides, c));
                let uy = y + m.baseline + m.underline_offset;
                self.overlays
                    .push(Instance::rect(x, uy, w, m.stroke, color));
                if flags.contains(Flags::DOUBLE_UNDERLINE) {
                    let uy2 = (uy + 2.0 * m.stroke).min(y + m.height - m.stroke);
                    self.overlays
                        .push(Instance::rect(x, uy2, w, m.stroke, color));
                }
            }
            if in_link && !flags.intersects(Flags::ALL_UNDERLINES) {
                let uy = y + m.baseline + m.underline_offset;
                self.overlays.push(Instance::rect(x, uy, w, m.stroke, fg));
            }
            if flags.contains(Flags::STRIKEOUT) {
                let sy = y + m.baseline - m.strikeout_offset;
                self.overlays.push(Instance::rect(x, sy, w, m.stroke, fg));
            }

            let has_zw = cell.zerowidth().is_some_and(|zw| !zw.is_empty());
            if ((cell.c == ' ' || cell.c == '\t') && !has_zw) || flags.contains(Flags::HIDDEN) {
                continue;
            }

            if !has_zw {
                let glyphs = &mut self.glyphs;
                let drawn =
                    boxdraw::draw(cell.c, x, y, w, m.height, m.stroke, |rx, ry, rw, rh, a| {
                        let alpha = (a * 255.0).round().clamp(0.0, 255.0) as u8;
                        glyphs.push(Instance::rect_alpha(rx, ry, rw, rh, fg, alpha));
                    });
                if drawn {
                    continue;
                }
            }

            // Exact (fractional) pen positions: each glyph is rasterized for its sub-pixel offset
            // and lands on whole pixels, so it stays sharp. Placed straight from the caches.
            self.placed.clear();
            let baseline = y + m.baseline;
            match self.ligature_cells.get(&(row, col)) {
                // Part of a ligature: this cell's share of the run's glyphs (maybe none).
                Some(&(start, len)) => {
                    let slice = &self.ligature_glyphs[start as usize..(start + len) as usize];
                    self.placed
                        .extend(slice.iter().map(|(g, dx)| g.place(x + dx, baseline)));
                }
                None => {
                    let shaped = self.fonts.shape(
                        cell.c,
                        cell.zerowidth(),
                        FontStyle::new(bold, italic),
                        flags.contains(Flags::WIDE_CHAR),
                        system_guard,
                    );
                    self.placed
                        .extend(shaped.iter().map(|g| g.place(x, baseline)));
                }
            }

            for idx in 0..self.placed.len() {
                let (key, gx, gy) = self.placed[idx];
                let Some(ag) = self
                    .atlas
                    .get(key, &mut self.fonts, system_guard, max_color_px)?
                else {
                    continue;
                };
                let mut pos = [gx as f32 + ag.left, gy as f32 - ag.top];
                let mut size = [ag.size[0] as f32, ag.size[1] as f32];

                // Fit color emoji bitmaps cleanly into the cell.
                if ag.is_color
                    && (size[0] > w + 1.0
                        || size[1] > m.height + 1.0
                        || pos[0] < x - 1.0
                        || pos[0] + size[0] > x + w + 1.0)
                {
                    let s = (w / size[0]).min(m.height / size[1]).min(1.0);
                    size = [(size[0] * s).round(), (size[1] * s).round()];
                    pos = [
                        x + ((w - size[0]) / 2.0).round(),
                        y + ((m.height - size[1]) / 2.0).round(),
                    ];
                }

                self.glyphs.push(Instance {
                    pos,
                    size,
                    uv_rect: [
                        u16_to_f16(ag.uv[0]),
                        u16_to_f16(ag.uv[1]),
                        u16_to_f16(ag.size[0]),
                        u16_to_f16(ag.size[1]),
                    ],
                    color: colors::to_rgba8(fg, 255),
                    kind: if ag.is_color { KIND_COLOR } else { KIND_MASK },
                    _pad: [0; 3],
                });
            }
        }
        flush_bg(&mut bg_run, &mut self.instances);

        // Cursor overlays are built separately so cursor blinking can toggle them in O(1).
        if drawn_cursor_shape == CursorShape::Hidden {
            self.cursor_fast_toggle = !has_selection;
            self.cursor_shown = false;
        } else {
            let x = pad + cursor_col as f32 * m.width;
            let y = pad + cursor_row as f32 * m.height;
            let thick = (m.stroke * 2.0).max(2.0).min(m.width / 2.0).round();
            match drawn_cursor_shape {
                CursorShape::Beam => {
                    self.cursor_instances
                        .push(Instance::rect(x, y, thick, m.height, cursor_color));
                    self.cursor_fast_toggle = !has_selection;
                    self.cursor_shown = cursor_visible;
                }
                CursorShape::Underline => {
                    let r =
                        Instance::rect(x, y + m.height - thick, cursor_width, thick, cursor_color);
                    self.cursor_instances.push(r);
                    self.cursor_fast_toggle = !has_selection;
                    self.cursor_shown = cursor_visible;
                }
                CursorShape::HollowBlock => {
                    let (w, h, t) = (cursor_width, m.height, m.stroke.max(1.0));
                    self.cursor_instances.extend([
                        Instance::rect(x, y, w, t, cursor_color),
                        Instance::rect(x, y + h - t, w, t, cursor_color),
                        Instance::rect(x, y, t, h, cursor_color),
                        Instance::rect(x + w - t, y, t, h, cursor_color),
                    ]);
                    self.cursor_fast_toggle = !has_selection;
                    self.cursor_shown = cursor_visible;
                }
                CursorShape::Block if blank_block_cursor => {
                    self.cursor_instances
                        .push(Instance::rect(x, y, cursor_width, m.height, cursor_color));
                    self.cursor_fast_toggle = true;
                    self.cursor_shown = cursor_visible;
                }
                CursorShape::Block | CursorShape::Hidden => {
                    self.cursor_fast_toggle = false;
                    self.cursor_shown = false;
                }
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::Config;
    use alacritty_terminal::vte::ansi::Processor;
    use std::time::Instant;

    use crate::terminal::TermSize;

    fn f16_to_f32(bits: u16) -> f32 {
        let exp = ((bits >> 10) & 0x1f) as i32;
        let mant = (bits & 0x03ff) as f32;
        if exp == 0 {
            mant * 2f32.powi(-24)
        } else {
            (1.0 + mant / 1024.0) * 2f32.powi(exp - 15)
        }
    }

    #[test]
    fn u16_to_f16_exact_for_atlas_range() {
        for v in 0..=2048u16 {
            assert_eq!(f16_to_f32(u16_to_f16(v)), v as f32, "mismatch for {v}");
        }
    }

    #[test]
    fn cursor_toggle_fast_path_for_blank_block_and_fallback_over_text() {
        let mut term = Term::new(
            Config::default(),
            &TermSize {
                columns: 40,
                lines: 10,
            },
            VoidListener,
        );
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, b"prompt$ ");
        let palette = Palette::default();
        let mut frame = FrameBuilder::new("", 16.0);

        // Cursor is on an empty space after "prompt$ ": fast toggle works in O(1).
        frame.build(
            &term,
            &palette,
            FrameOptions {
                focused: true,
                padding: 4.0,
                cursor_visible: true,
                search: None,
                search_focus: None,
                link: None,
            },
        );
        let on_count = frame.instances.len();
        let gen1 = frame.generation;
        assert!(frame.toggle_cursor(false));
        assert_eq!(frame.instances.len(), on_count - 1);
        assert!(frame.generation > gen1);
        assert!(frame.toggle_cursor(true));
        assert_eq!(frame.instances.len(), on_count);

        // Move cursor left onto '$' (non-space): filled block cursor recolors glyph -> fallback.
        parser.advance(&mut term, b"\x1b[2D");
        frame.build(
            &term,
            &palette,
            FrameOptions {
                focused: true,
                padding: 4.0,
                cursor_visible: true,
                search: None,
                search_focus: None,
                link: None,
            },
        );
        assert!(!frame.toggle_cursor(false));
    }

    /// A full 200x60 screen of colored text.
    fn full_screen() -> Term<VoidListener> {
        let mut term = Term::new(
            Config::default(),
            &TermSize {
                columns: 200,
                lines: 60,
            },
            VoidListener,
        );
        let mut parser: Processor = Processor::new();
        let line = "\x1b[32mfn\x1b[0m \x1b[1mmain\x1b[0m() -> Result<(), Error> { let x = a != b && c >= d; println!(\"{x}\"); } // \x1b[3mcomment\x1b[0m ";
        for _ in 0..60 {
            let text: String = line.chars().cycle().take(260).collect();
            parser.advance(&mut term, text.as_bytes());
            parser.advance(&mut term, b"\r\n");
        }
        term
    }

    /// Time to build one frame (run with `cargo test --release -- --ignored --nocapture bench_`).
    #[test]
    #[ignore]
    fn bench_frame_build() {
        let term = full_screen();
        let palette = Palette::default();
        for ligatures in [false, true] {
            let mut frame = FrameBuilder::new("", 16.0);
            frame.ligatures = ligatures;
            let options = || FrameOptions {
                focused: true,
                padding: 4.0,
                cursor_visible: true,
                search: None,
                search_focus: None,
                link: None,
            };
            // Warm up the glyph caches and atlas.
            frame.build(&term, &palette, options());
            let frames = 300;
            let start = Instant::now();
            for _ in 0..frames {
                frame.build(&term, &palette, options());
            }
            let per_frame = start.elapsed().as_secs_f64() * 1000.0 / frames as f64;
            println!(
                "frame build (200x60, ligatures {ligatures}): {per_frame:.3} ms, {} instances",
                frame.instances.len()
            );
        }
    }
}
