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
use alacritty_terminal::vte::ansi::{CursorShape, NamedColor, Rgb};

use crate::atlas::{Atlas, AtlasFull};
use crate::boxdraw;
use crate::colors::{self, Palette};
use cosmic_text::CacheKey;

use crate::font::{CellMetrics, FontStyle, Fonts, ShapedGlyph};

const KIND_RECT: f32 = 0.0;
const KIND_MASK: f32 = 1.0;
const KIND_COLOR: f32 = 2.0;

/// Extra lines searched above and below the viewport, so matches that start off-screen (and wrap
/// into view) are still highlighted.
const SEARCH_MARGIN_LINES: i32 = 50;
/// Upper bound on highlighted matches per frame (e.g. a pattern matching every character).
const MAX_VISIBLE_MATCHES: usize = 10_000;

/// One quad. Must match the vertex layout in `terminalview.cpp` and `shaders/terminal.vert`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Instance {
    pos: [f32; 2],
    size: [f32; 2],
    uv_pos: [f32; 2],
    uv_size: [f32; 2],
    color: [f32; 4],
    kind: f32,
}

impl Instance {
    fn rect(x: f32, y: f32, w: f32, h: f32, color: Rgb) -> Self {
        Self {
            pos: [x, y],
            size: [w, h],
            uv_pos: [0.0; 2],
            uv_size: [0.0; 2],
            color: colors::to_f32(color),
            kind: KIND_RECT,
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
    /// Final instance list: backgrounds, then glyphs, then decorations and cursor.
    /// While building it holds just the backgrounds (no separate buffer to copy from); the glyphs
    /// and overlays are appended when the frame is done.
    pub instances: Vec<Instance>,
    glyphs: Vec<Instance>,
    overlays: Vec<Instance>,
    /// The current cell's glyphs, placed: atlas key and whole-pixel position (reused buffer).
    placed: Vec<(CacheKey, i32, i32)>,
    /// Search matches in and around the viewport, in grid order.
    matches: Vec<Match>,
    /// Draw ligatures (for fonts that have them, e.g. Fira Code): runs of symbols are shaped
    /// together.
    pub ligatures: bool,
    /// This frame's ligature glyphs per visible cell (row, column), with their x offsets.
    ligature_cells: HashMap<(i32, usize), Vec<(ShapedGlyph, f32)>>,
}

impl FrameBuilder {
    pub(crate) fn new(family: &str, font_px: f32) -> Self {
        Self {
            fonts: Fonts::new(family, font_px),
            atlas: Atlas::default(),
            clear_color: colors::BACKGROUND,
            instances: Vec::new(),
            glyphs: Vec::new(),
            overlays: Vec::new(),
            placed: Vec::new(),
            matches: Vec::new(),
            ligatures: false,
            ligature_cells: HashMap::default(),
        }
    }

    pub(crate) fn cell(&self) -> CellMetrics {
        self.fonts.metrics
    }

    pub(crate) fn set_font_size(&mut self, px: f32) {
        self.fonts.set_size(px);
        self.atlas.clear();
    }

    pub(crate) fn set_line_spacing(&mut self, px: f32) {
        self.fonts.set_line_spacing(px);
    }

    pub(crate) fn set_font(&mut self, family: &str, px: f32) {
        self.fonts.set_font(family, px);
        self.atlas.clear();
    }

    /// Raw bytes of the instance list, for upload to a GPU vertex buffer.
    pub(crate) fn instance_bytes(&self) -> &[u8] {
        // SAFETY: Instance is repr(C) and made only of f32s, so it has no padding.
        unsafe {
            std::slice::from_raw_parts(
                self.instances.as_ptr().cast(),
                size_of_val(self.instances.as_slice()),
            )
        }
    }

    /// Build the frame from the terminal state. Call while holding the term lock.
    pub(crate) fn build<T: EventListener>(&mut self, term: &Term<T>, palette: &Palette, options: FrameOptions<'_>) {
        let FrameOptions { focused, padding, cursor_visible, search, search_focus, link } = options;
        self.atlas.clear_uploads();
        self.find_visible_matches(term, search);
        if self.build_inner(term, palette, focused, padding, search_focus, cursor_visible, link).is_err() {
            // Atlas overflowed: a bigger one if it can grow, and rebuild once.
            self.atlas.grow_or_clear();
            if self.build_inner(term, palette, focused, padding, search_focus, cursor_visible, link).is_err() {
                log::warn!("glyph atlas too small for current frame");
            }
        }
        self.instances.extend_from_slice(&self.glyphs);
        self.instances.extend_from_slice(&self.overlays);
    }

    /// With ligatures on: find runs of two or more ASCII symbols in the visible rows (same style,
    /// one cell each) and the cells the font draws ligatures for.
    fn find_ligatures<T>(&mut self, term: &Term<T>, offset: i32) {
        self.ligature_cells.clear();
        if !self.ligatures {
            return;
        }
        let grid = term.grid();
        let columns = grid.columns();
        for row in 0..grid.screen_lines() as i32 {
            let line = &grid[Line(row - offset)];
            let mut col = 0;
            while col < columns {
                let symbol = |c: usize| {
                    let cell = &line[Column(c)];
                    (cell.c.is_ascii_punctuation()
                        && cell.zerowidth().is_none()
                        && !cell.flags.intersects(Flags::WIDE_CHAR | Flags::HIDDEN))
                    .then(|| FontStyle::new(cell.flags.contains(Flags::BOLD), cell.flags.contains(Flags::ITALIC)))
                };
                let Some(style) = symbol(col) else {
                    col += 1;
                    continue;
                };
                let start = col;
                let mut run = String::new();
                while col < columns && symbol(col) == Some(style) {
                    run.push(line[Column(col)].c);
                    col += 1;
                }
                if run.len() < 2 {
                    continue;
                }
                if let Some(cells) = self.fonts.ligatures(&run, style) {
                    for (i, glyphs) in cells.iter().enumerate() {
                        self.ligature_cells.insert((row, start + i), glyphs.clone());
                    }
                }
            }
        }
    }

    fn find_visible_matches<T>(&mut self, term: &Term<T>, search: Option<&mut RegexSearch>) {
        self.matches.clear();
        let Some(regex) = search else { return };
        let offset = term.grid().display_offset() as i32;
        let lines = term.screen_lines() as i32;
        let top = Line(-offset - SEARCH_MARGIN_LINES).max(term.topmost_line());
        let bottom = Line(lines - 1 - offset + SEARCH_MARGIN_LINES).min(term.bottommost_line());
        let start = Point::new(top, Column(0));
        let end = Point::new(bottom, term.last_column());
        self.matches
            .extend(RegexIter::new(start, end, Direction::Right, term, regex).take(MAX_VISIBLE_MATCHES));
    }

    // The options of `FrameOptions`, unpacked (the search state is used before this).
    #[allow(clippy::too_many_arguments)]
    fn build_inner<T: EventListener>(
        &mut self,
        term: &Term<T>,
        palette: &Palette,
        focused: bool,
        pad: f32,
        focus: Option<&Match>,
        cursor_visible: bool,
        link: Option<(Point, Point)>,
    ) -> Result<(), AtlasFull> {
        self.instances.clear();
        self.glyphs.clear();
        self.overlays.clear();

        let m = self.fonts.metrics;
        let content = term.renderable_content();
        let overrides = content.colors;
        let offset = content.display_offset as i32;
        let mut cursor = content.cursor;
        // The "off" phase of a blinking cursor.
        if !cursor_visible {
            cursor.shape = CursorShape::Hidden;
        }
        let cursor_row = cursor.point.line.0 + offset;
        let cursor_col = cursor.point.column.0;
        let selection = content.selection;

        let default_bg = palette.indexed(overrides, NamedColor::Background as usize);
        let cursor_color = palette.indexed(overrides, NamedColor::Cursor as usize);
        self.clear_color = default_bg;

        self.find_ligatures(term, offset);
        let mut placed = std::mem::take(&mut self.placed);
        let mut cursor_width = m.width;
        let matches = std::mem::take(&mut self.matches);
        let mut next_match = 0;

        for indexed in content.display_iter {
            let cell = indexed.cell;
            let flags = cell.flags;
            if flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }

            let row = indexed.point.line.0 + offset;
            let col = indexed.point.column.0;
            let x = pad + col as f32 * m.width;
            let y = pad + row as f32 * m.height;
            let w = if flags.contains(Flags::WIDE_CHAR) { 2.0 * m.width } else { m.width };

            let bold = flags.contains(Flags::BOLD);
            let italic = flags.contains(Flags::ITALIC);
            let mut fg = palette.resolve_fg(overrides, cell.fg, bold, flags.contains(Flags::DIM));
            let mut bg = palette.resolve(overrides, cell.bg);
            if flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }

            // Search highlights. Cells arrive in grid order, as do the matches.
            let point = indexed.point;
            while next_match < matches.len() && *matches[next_match].end() < point {
                next_match += 1;
            }
            if next_match < matches.len() && *matches[next_match].start() <= point {
                let is_focus = focus.is_some_and(|f| f.contains(&point));
                bg = if is_focus { colors::SEARCH_FOCUS_BG } else { colors::SEARCH_MATCH_BG };
                fg = colors::SEARCH_FG;
            }

            if selection.is_some_and(|s| s.contains_cell(&indexed, cursor.point, cursor.shape)) {
                bg = palette.selection();
            }

            let is_cursor = row == cursor_row && col == cursor_col;
            if is_cursor {
                cursor_width = w;
                if focused && cursor.shape == CursorShape::Block {
                    fg = bg;
                    bg = cursor_color;
                }
            }

            if bg != default_bg {
                self.instances.push(Instance::rect(x, y, w, m.height, bg));
            }

            // Text decorations.
            if flags.intersects(Flags::ALL_UNDERLINES) {
                let color = cell.underline_color().map_or(fg, |c| palette.resolve(overrides, c));
                let uy = y + m.baseline + m.underline_offset;
                self.overlays.push(Instance::rect(x, uy, w, m.stroke, color));
                if flags.contains(Flags::DOUBLE_UNDERLINE) {
                    let uy2 = (uy + 2.0 * m.stroke).min(y + m.height - m.stroke);
                    self.overlays.push(Instance::rect(x, uy2, w, m.stroke, color));
                }
            }
            // The link under the pointer.
            if link.is_some_and(|(start, end)| start <= point && point <= end)
                && !flags.intersects(Flags::ALL_UNDERLINES)
            {
                let uy = y + m.baseline + m.underline_offset;
                self.overlays.push(Instance::rect(x, uy, w, m.stroke, fg));
            }
            if flags.contains(Flags::STRIKEOUT) {
                let sy = y + m.baseline - m.strikeout_offset;
                self.overlays.push(Instance::rect(x, sy, w, m.stroke, fg));
            }

            if cell.c == ' ' || cell.c == '\t' || flags.contains(Flags::HIDDEN) {
                continue;
            }

            if cell.zerowidth().is_none() {
                let glyphs = &mut self.glyphs;
                let drawn = boxdraw::draw(cell.c, x, y, m.width, m.height, m.stroke, |rx, ry, rw, rh, a| {
                    let mut r = Instance::rect(rx, ry, rw, rh, fg);
                    r.color[3] = a;
                    glyphs.push(r);
                });
                if drawn {
                    continue;
                }
            }

            // Exact (fractional) pen positions: each glyph is rasterized for its sub-pixel offset
            // and lands on whole pixels, so it stays sharp. Placed straight from the caches.
            placed.clear();
            let baseline = y + m.baseline;
            match self.ligature_cells.get(&(row, col)) {
                // Part of a ligature: this cell's share of the run's glyphs (maybe none).
                Some(glyphs) => placed.extend(glyphs.iter().map(|(g, dx)| g.place(x + dx, baseline))),
                None => placed.extend(
                    self.fonts.shape(cell.c, cell.zerowidth(), FontStyle::new(bold, italic)).iter().map(|g| g.place(x, baseline)),
                ),
            }

            for &(key, gx, gy) in &placed {
                let Some(ag) = self.atlas.get(key, &mut self.fonts)? else {
                    continue;
                };
                let mut pos = [gx as f32 + ag.left, gy as f32 - ag.top];
                let mut size = ag.size;

                // Color bitmaps (emoji) often come in fixed large strikes: fit them to the cell.
                if ag.is_color && (size[0] > w + 1.0 || size[1] > m.height + 1.0) {
                    let s = (w / size[0]).min(m.height / size[1]);
                    size = [(size[0] * s).round(), (size[1] * s).round()];
                    pos = [x + ((w - size[0]) / 2.0).round(), y + ((m.height - size[1]) / 2.0).round()];
                }

                self.glyphs.push(Instance {
                    pos,
                    size,
                    uv_pos: ag.uv,
                    uv_size: ag.size,
                    color: colors::to_f32(fg),
                    kind: if ag.is_color { KIND_COLOR } else { KIND_MASK },
                });
            }
        }
        self.placed = placed;
        self.matches = matches;

        // Non-block cursors are drawn on top.
        let screen_lines = term.grid().screen_lines() as i32;
        if cursor.shape != CursorShape::Hidden && (0..screen_lines).contains(&cursor_row) {
            let x = pad + cursor_col as f32 * m.width;
            let y = pad + cursor_row as f32 * m.height;
            let thick = (m.stroke * 2.0).max(2.0).min(m.width / 2.0).round();
            let shape = if focused { cursor.shape } else { CursorShape::HollowBlock };
            match shape {
                CursorShape::Beam => {
                    self.overlays.push(Instance::rect(x, y, thick, m.height, cursor_color));
                },
                CursorShape::Underline => {
                    let r = Instance::rect(x, y + m.height - thick, cursor_width, thick, cursor_color);
                    self.overlays.push(r);
                },
                CursorShape::HollowBlock => {
                    let (w, h, t) = (cursor_width, m.height, m.stroke.max(1.0));
                    self.overlays.extend([
                        Instance::rect(x, y, w, t, cursor_color),
                        Instance::rect(x, y + h - t, w, t, cursor_color),
                        Instance::rect(x, y, t, h, cursor_color),
                        Instance::rect(x + w - t, y, t, h, cursor_color),
                    ]);
                },
                CursorShape::Block | CursorShape::Hidden => {},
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

    /// A full 200x60 screen of colored text.
    fn full_screen() -> Term<VoidListener> {
        let mut term = Term::new(Config::default(), &TermSize { columns: 200, lines: 60 }, VoidListener);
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
            println!("frame build (200x60, ligatures {ligatures}): {per_frame:.3} ms, {} instances", frame.instances.len());
        }
    }
}
