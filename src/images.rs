//! Images in the terminal: Sixel (`ESC P … q … ST`) and the kitty graphics protocol
//! (`ESC _ G … ST`), as sent by img2sixel, chafa, `kitten icat`, yazi, timg and others.
//!
//! The shell-integration scanner hands these sequences here. An image is decoded and stored (see
//! `ImageStore`; the real store is in cpp/images.h), and in the output stream it's replaced by a
//! marker: an OSC 8 hyperlink with a private address on the cell where the image starts, then
//! cursor movement past the image. The marker scrolls with the text and goes away with it, so the
//! terminal finds the images to draw by looking for markers (`ImageMark::parse`).

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};

use base64::Engine;
use rustc_hash::FxHashSet;

/// Address of the hyperlink that marks an image's top-left cell.
pub(crate) const IMAGE_URI: &str = "tenebraetermy-image:";

/// Maximum size of a single encoded/raw image transfer.
pub(crate) const MAX_GRAPHIC: usize = 256 * 1024 * 1024;

/// Maximum width or height in terminal cells for a placed image.
const MAX_IMAGE_CELLS: u32 = 512;

/// Image ids, shared by all terminals (the store is shared).
static NEXT_ID: AtomicU32 = AtomicU32::new(1);

fn next_id() -> u32 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

/// Where decoded images go.
pub(crate) trait ImageStore {
    /// Store an image (`format`: 32 RGBA, 24 RGB, 100 PNG or another format the store reads),
    /// returning its size in pixels.
    fn store(
        &mut self,
        id: u32,
        format: u32,
        width: u32,
        height: u32,
        zlib: bool,
        data: &[u8],
    ) -> Option<(u32, u32)>;
    fn remove(&mut self, id: u32);
    /// The size of a stored image, if it's still there.
    fn size(&self, id: u32) -> Option<(u32, u32)>;
}

/// An image placed in the terminal, as recorded in its marker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ImageMark {
    pub id: u32,
    /// Size in cells.
    pub columns: u32,
    pub rows: u32,
    /// Size in pixels.
    pub width: u32,
    pub height: u32,
    /// Stretch the image over its cells (kitty `c`/`r`), instead of its own pixel size.
    pub fit: bool,
}

impl ImageMark {
    fn uri(&self) -> String {
        format!(
            "{IMAGE_URI}{}:{}:{}:{}:{}:{}",
            self.id, self.columns, self.rows, self.width, self.height, self.fit as u8
        )
    }

    pub(crate) fn parse(uri: &str) -> Option<Self> {
        let mut fields = uri
            .strip_prefix(IMAGE_URI)?
            .split(':')
            .map(|f| f.parse::<u32>().ok());
        let mut next = || fields.next().flatten();
        Some(Self {
            id: next()?,
            columns: next()?,
            rows: next()?,
            width: next()?,
            height: next()?,
            fit: next()? != 0,
        })
    }
}

/// Whether a cell's hyperlink is an image marker.
pub(crate) fn is_image_mark(uri: &str) -> bool {
    uri.starts_with(IMAGE_URI)
}

/// How the cursor moves after an image.
#[derive(Clone, Copy, PartialEq, Eq)]
enum After {
    /// Sixel: to the start of the line below the image.
    NextLine,
    /// kitty: to the image's last row, after its last column.
    Right,
    /// kitty with `C=1`: stays.
    Stay,
}

/// Write the marker for an image at the cursor, and move the cursor past it.
fn place(out: &mut Vec<u8>, mark: ImageMark, after: After, sequence: u32) {
    // A marked space at the cursor; backspace returns to it.
    out.extend_from_slice(
        format!(
            "\x1b]8;id=tenebraetermy-image-{sequence};{}\x1b\\ \x1b]8;;\x1b\\\x08",
            mark.uri()
        )
        .as_bytes(),
    );
    match after {
        After::NextLine => {
            out.extend(std::iter::repeat_n(b'\n', mark.rows as usize));
            out.push(b'\r');
        }
        After::Right => {
            out.extend(std::iter::repeat_n(
                b'\n',
                mark.rows.saturating_sub(1) as usize,
            ));
            out.extend_from_slice(format!("\x1b[{}C", mark.columns).as_bytes());
        }
        After::Stay => {}
    }
}

struct PendingKitty {
    keys: HashMap<char, String>,
    data: Vec<u8>,
    overflow: bool,
}

/// Images for one terminal: kitty's pending chunks and image numbers.
#[derive(Default)]
pub(crate) struct Graphics {
    /// A chunked kitty transmission (`m=1`): the first chunk's keys and the data so far.
    pending: Option<PendingKitty>,
    /// kitty image numbers (`i=`) chosen by the program → store ids.
    client_ids: HashMap<u32, u32>,
    /// Store ids of this terminal's images.
    owned: FxHashSet<u32>,
    placements: u32,
    /// The most rows any image placed here covers (how far above the screen to look for one).
    pub(crate) tallest: u32,
}

impl Graphics {
    /// Remove all images owned by this terminal from the shared store (called on tab close).
    pub(crate) fn clear_store(&mut self, store: &mut dyn ImageStore) {
        for id in self.owned.drain() {
            store.remove(id);
        }
        self.client_ids.clear();
        self.pending = None;
    }

    /// A Sixel image (`params`: the DCS parameters, `data`: what follows `q`).
    pub(crate) fn sixel(
        &mut self,
        params: &[u8],
        data: &[u8],
        cell: (u32, u32),
        store: &mut dyn ImageStore,
        out: &mut Vec<u8>,
    ) {
        let transparent = params
            .split(|&b| b == b';')
            .nth(1)
            .is_some_and(|p| p == b"1");
        let Some((width, height, rgba)) = decode_sixel(data, transparent) else {
            return;
        };
        let id = next_id();
        if store.store(id, 32, width, height, false, &rgba).is_none() {
            return;
        }
        self.owned.insert(id);
        let mark = ImageMark {
            id,
            columns: width.div_ceil(cell.0.max(1)).clamp(1, MAX_IMAGE_CELLS),
            rows: height.div_ceil(cell.1.max(1)).clamp(1, MAX_IMAGE_CELLS),
            width,
            height,
            fit: false,
        };
        self.placements += 1;
        self.tallest = self.tallest.max(mark.rows);
        place(out, mark, After::NextLine, self.placements);
    }

    /// A kitty graphics command (`body`: after `ESC _ G`). Replies to the program go to `reply`.
    /// Returns `true` if any stored image was deleted or replaced.
    pub(crate) fn kitty(
        &mut self,
        body: &[u8],
        cell: (u32, u32),
        store: &mut dyn ImageStore,
        out: &mut Vec<u8>,
        reply: &mut Vec<u8>,
    ) -> bool {
        let (control, payload) = match body.iter().position(|&b| b == b';') {
            Some(i) => (&body[..i], &body[i + 1..]),
            None => (body, &[][..]),
        };
        let mut keys: HashMap<char, String> = HashMap::new();
        for kv in std::str::from_utf8(control).unwrap_or("").split(',') {
            if let Some((k, v)) = kv.split_once('=')
                && k.len() == 1
                && let Some(ch) = k.chars().next()
            {
                keys.insert(ch, v.to_owned());
            }
        }
        let more = keys.get(&'m').is_some_and(|m| m == "1");
        // A new command with action/format/medium/delete keys discards any abandoned chunked upload.
        let starts_new_command = keys.contains_key(&'a')
            || keys.contains_key(&'f')
            || keys.contains_key(&'t')
            || keys.contains_key(&'d');
        if starts_new_command {
            self.pending = None;
        }

        // Chunked transmission: the first chunk has the keys, later ones just data.
        match self.pending.take() {
            Some(mut pending) => {
                if !pending.overflow {
                    if pending.data.len().saturating_add(payload.len()) > MAX_GRAPHIC {
                        pending.overflow = true;
                        pending.data.clear();
                        pending.data.shrink_to_fit();
                    } else {
                        pending.data.extend_from_slice(payload);
                    }
                }
                if more {
                    self.pending = Some(pending);
                    return false;
                }
                if pending.overflow {
                    let client = pending
                        .keys
                        .get(&'i')
                        .and_then(|v| v.parse::<u32>().ok())
                        .unwrap_or(0);
                    let quiet = pending
                        .keys
                        .get(&'q')
                        .and_then(|v| v.parse::<u32>().ok())
                        .unwrap_or(0);
                    if client != 0 && quiet < 2 {
                        reply.extend_from_slice(
                            format!("\x1b_Gi={client};ENOMEM:image too large\x1b\\").as_bytes(),
                        );
                    }
                    return false;
                }
                self.kitty_command(&pending.keys, &pending.data, cell, store, out, reply)
            }
            None if more => {
                let overflow = payload.len() > MAX_GRAPHIC;
                let data = if overflow {
                    Vec::new()
                } else {
                    payload.to_vec()
                };
                self.pending = Some(PendingKitty {
                    keys,
                    data,
                    overflow,
                });
                false
            }
            None => self.kitty_command(&keys, payload, cell, store, out, reply),
        }
    }

    fn kitty_command(
        &mut self,
        keys: &HashMap<char, String>,
        data: &[u8],
        cell: (u32, u32),
        store: &mut dyn ImageStore,
        out: &mut Vec<u8>,
        reply: &mut Vec<u8>,
    ) -> bool {
        let text = |k: char, default: &'static str| keys.get(&k).map_or(default, String::as_str);
        let number = |k: char| {
            keys.get(&k)
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(0)
        };
        let action = text('a', "t");
        let client = number('i');
        let quiet = number('q');
        let mut answer = |message: &str, error: bool| {
            if client == 0 || quiet >= 2 || quiet == 1 && !error {
                return;
            }
            reply.extend_from_slice(format!("\x1b_Gi={client};{message}\x1b\\").as_bytes());
        };

        match action {
            "d" => {
                // Delete: all of this terminal's images, or one by number.
                let mut deleted = false;
                match text('d', "a") {
                    "i" | "I" => {
                        if let Some(id) = self.client_ids.remove(&client) {
                            self.owned.remove(&id);
                            store.remove(id);
                            deleted = true;
                        }
                    }
                    _ => {
                        if !self.owned.is_empty() {
                            for id in self.owned.drain() {
                                store.remove(id);
                            }
                            self.client_ids.clear();
                            deleted = true;
                        }
                    }
                }
                deleted
            }
            "p" => {
                // Show an image sent earlier (a=t).
                let Some((id, (width, height))) = self
                    .client_ids
                    .get(&client)
                    .and_then(|&id| Some((id, store.size(id)?)))
                else {
                    answer("ENOENT:no such image", true);
                    return false;
                };
                self.display(keys, id, width, height, cell, out);
                answer("OK", false);
                false
            }
            "t" | "T" | "q" => {
                let bytes = match text('t', "d") {
                    "d" => base64::engine::general_purpose::STANDARD
                        .decode(strip_whitespace(data).as_ref())
                        .ok(),
                    medium @ ("f" | "t") => read_file(data, medium == "t"),
                    _ => None,
                };
                let Some(bytes) = bytes else {
                    answer("EBADF:can't read the image data", true);
                    return false;
                };
                let format = match number('f') {
                    0 => 32,
                    f => f,
                };
                let zlib = text('o', "") == "z";
                let id = next_id();
                let Some((width, height)) =
                    store.store(id, format, number('s'), number('v'), zlib, &bytes)
                else {
                    answer("EINVAL:not an image this terminal can show", true);
                    return false;
                };
                if action == "q" {
                    // Only checking that it would work.
                    store.remove(id);
                    answer("OK", false);
                    return false;
                }
                self.owned.insert(id);
                let mut replaced = false;
                if client != 0
                    && let Some(old) = self.client_ids.insert(client, id)
                {
                    self.owned.remove(&old);
                    store.remove(old);
                    replaced = true;
                }
                if action == "T" {
                    self.display(keys, id, width, height, cell, out);
                }
                answer("OK", false);
                replaced
            }
            _ => {
                answer("EINVAL:unsupported action", true);
                false
            }
        }
    }

    /// Show a stored image at the cursor (kitty `c`/`r` give its size in cells).
    fn display(
        &mut self,
        keys: &HashMap<char, String>,
        id: u32,
        width: u32,
        height: u32,
        cell: (u32, u32),
        out: &mut Vec<u8>,
    ) {
        let number = |k: char| {
            keys.get(&k)
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(0)
        };
        let (columns, rows) = (number('c'), number('r'));
        let mark = ImageMark {
            id,
            columns: (if columns > 0 {
                columns
            } else {
                width.div_ceil(cell.0.max(1))
            })
            .clamp(1, MAX_IMAGE_CELLS),
            rows: (if rows > 0 {
                rows
            } else {
                height.div_ceil(cell.1.max(1))
            })
            .clamp(1, MAX_IMAGE_CELLS),
            width,
            height,
            fit: columns > 0 || rows > 0,
        };
        self.placements += 1;
        let after = if number('C') == 1 {
            After::Stay
        } else {
            After::Right
        };
        self.tallest = self.tallest.max(mark.rows);
        place(out, mark, after, self.placements);
    }
}

fn strip_whitespace(data: &[u8]) -> Cow<'_, [u8]> {
    if !data.iter().any(u8::is_ascii_whitespace) {
        return Cow::Borrowed(data);
    }
    Cow::Owned(
        data.iter()
            .copied()
            .filter(|b| !b.is_ascii_whitespace())
            .collect(),
    )
}

/// kitty `t=f` / `t=t`: the data is a base64 file path; temporary files are deleted after reading.
fn read_file(data: &[u8], temporary: bool) -> Option<Vec<u8>> {
    if data.len() > 8192 {
        return None;
    }
    let path = base64::engine::general_purpose::STANDARD
        .decode(strip_whitespace(data).as_ref())
        .ok()?;
    let path = std::path::PathBuf::from(String::from_utf8(path).ok()?);
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > MAX_GRAPHIC as u64 {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    if temporary && let Ok(canonical) = std::fs::canonicalize(&path) {
        // Only files the protocol says may be deleted: inside a temporary folder, with its marker name.
        let in_temp = std::fs::canonicalize(std::env::temp_dir())
            .is_ok_and(|tmp| canonical.starts_with(tmp))
            || std::fs::canonicalize("/dev/shm").is_ok_and(|shm| canonical.starts_with(shm));
        let has_marker = canonical
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.contains("tty-graphics-protocol"));
        if in_temp
            && has_marker
            && let Err(e) = std::fs::remove_file(&canonical)
        {
            log::debug!("couldn't delete {}: {e}", canonical.display());
        }
    }
    Some(bytes)
}

/// The VT340's 16 default colors (Sixel color registers 0-15), as RGB percentages.
const SIXEL_PALETTE: [(u32, u32, u32); 16] = [
    (0, 0, 0),
    (20, 20, 80),
    (80, 13, 13),
    (20, 80, 20),
    (80, 20, 80),
    (20, 80, 80),
    (80, 80, 20),
    (53, 53, 53),
    (26, 26, 26),
    (33, 33, 60),
    (60, 26, 26),
    (33, 60, 33),
    (60, 33, 60),
    (33, 60, 60),
    (60, 60, 33),
    (80, 80, 80),
];

fn percent(value: u32) -> u8 {
    ((value.min(100) * 255 + 50) / 100) as u8
}

/// DEC HLS (hue 0 = blue) to RGB, percentages in.
fn hls(h: u32, l: u32, s: u32) -> [u8; 3] {
    let (h, l, s) = (
        ((h + 240) % 360) as f64,
        l.min(100) as f64 / 100.0,
        s.min(100) as f64 / 100.0,
    );
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r, g, b].map(|v| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8)
}

/// Decode Sixel data (after `q`) to RGBA. Pixels the image doesn't paint are transparent if
/// `transparent` (P2 = 1), otherwise color register 0.
pub(crate) fn decode_sixel(data: &[u8], transparent: bool) -> Option<(u32, u32, Vec<u8>)> {
    const MAX_SIDE: usize = 16384;
    const MAX_PIXELS: usize = 50_000_000;

    fn number(data: &[u8], i: &mut usize) -> u32 {
        let mut value: u32 = 0;
        while *i < data.len() && data[*i].is_ascii_digit() {
            value = value
                .saturating_mul(10)
                .saturating_add(u32::from(data[*i] - b'0'));
            *i += 1;
        }
        value
    }
    fn numbers(data: &[u8], i: &mut usize) -> ([u32; 5], usize) {
        let mut values = [0u32; 5];
        values[0] = number(data, i);
        let mut len = 1;
        while *i < data.len() && data[*i] == b';' {
            *i += 1;
            let n = number(data, i);
            if len < values.len() {
                values[len] = n;
                len += 1;
            }
        }
        (values, len)
    }

    // Pass 1: find dimensions without allocating the pixel buffer or computing palette colors.
    let mut size = (0usize, 0usize);
    let mut declared = (0usize, 0usize);
    {
        let (mut x, mut y) = (0usize, 0usize);
        let mut i = 0;
        while i < data.len() {
            let byte = data[i];
            i += 1;
            let mut count = 1usize;
            let sixel = match byte {
                b'"' => {
                    let (v, len) = numbers(data, &mut i);
                    if len >= 4 {
                        declared = (v[2] as usize, v[3] as usize);
                    }
                    continue;
                }
                b'#' => {
                    let _ = numbers(data, &mut i);
                    continue;
                }
                b'!' => {
                    count = (number(data, &mut i) as usize).clamp(1, MAX_SIDE);
                    match data.get(i) {
                        Some(&b @ 63..=126) => {
                            i += 1;
                            b
                        }
                        _ => continue,
                    }
                }
                b'$' => {
                    x = 0;
                    continue;
                }
                b'-' => {
                    x = 0;
                    y += 6;
                    continue;
                }
                63..=126 => byte,
                _ => continue,
            };
            let bits = sixel - 63;
            if bits != 0 {
                size.0 = size.0.max(x + count);
                let top = 7 - bits.leading_zeros() as usize;
                size.1 = size.1.max(y + top + 1);
            }
            x += count;
            if x > MAX_SIDE {
                return None;
            }
        }
    }

    let (width, height) = (
        size.0.max(declared.0).min(MAX_SIDE),
        size.1.max(declared.1).min(MAX_SIDE),
    );
    if width == 0 || height == 0 || width * height > MAX_PIXELS {
        return None;
    }

    // Pass 2: paint pixels. Unpainted pixels start with alpha 0 so `#0` redefinitions apply cleanly.
    let mut palette = [[0u8; 3]; 1024];
    for (slot, &(r, g, b)) in palette.iter_mut().zip(SIXEL_PALETTE.iter()) {
        *slot = [percent(r), percent(g), percent(b)];
    }
    let mut pixels = vec![0u8; width * height * 4];
    let (mut x, mut y, mut color) = (0usize, 0usize, 0usize);
    let mut i = 0;
    while i < data.len() {
        let byte = data[i];
        i += 1;
        let mut count = 1usize;
        let sixel = match byte {
            b'"' => {
                let _ = numbers(data, &mut i);
                continue;
            }
            b'#' => {
                let (v, len) = numbers(data, &mut i);
                let register = (v[0] as usize).min(1023);
                if len >= 5 {
                    palette[register] = match v[1] {
                        1 => hls(v[2], v[3], v[4]),
                        _ => [percent(v[2]), percent(v[3]), percent(v[4])],
                    };
                }
                color = register;
                continue;
            }
            b'!' => {
                count = (number(data, &mut i) as usize).clamp(1, MAX_SIDE);
                match data.get(i) {
                    Some(&b @ 63..=126) => {
                        i += 1;
                        b
                    }
                    _ => continue,
                }
            }
            b'$' => {
                x = 0;
                continue;
            }
            b'-' => {
                x = 0;
                y += 6;
                continue;
            }
            63..=126 => byte,
            _ => continue,
        };
        let bits = sixel - 63;
        if bits != 0 && x < width {
            let span = count.min(width - x);
            let [r, g, b] = palette[color];
            let rgba = [r, g, b, 255];
            for bit in 0..6 {
                if bits & (1 << bit) == 0 {
                    continue;
                }
                let py = y + bit;
                if py >= height {
                    break;
                }
                let row_start = (py * width + x) * 4;
                for px in pixels[row_start..row_start + span * 4]
                    .as_chunks_mut::<4>()
                    .0
                {
                    *px = rgba;
                }
            }
        }
        x += count;
    }

    if !transparent {
        let bg = [palette[0][0], palette[0][1], palette[0][2], 255];
        for px in pixels.as_chunks_mut::<4>().0 {
            if px[3] == 0 {
                *px = bg;
            }
        }
    }

    Some((width as u32, height as u32, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct MemoryStore(HashMap<u32, (u32, u32)>);

    impl ImageStore for MemoryStore {
        fn store(
            &mut self,
            id: u32,
            format: u32,
            width: u32,
            height: u32,
            _zlib: bool,
            data: &[u8],
        ) -> Option<(u32, u32)> {
            let size = match format {
                32 if data.len() >= (width * height * 4) as usize => (width, height),
                24 if data.len() >= (width * height * 3) as usize => (width, height),
                100 if data.starts_with(b"\x89PNG") => (10, 20),
                _ => return None,
            };
            self.0.insert(id, size);
            Some(size)
        }
        fn remove(&mut self, id: u32) {
            self.0.remove(&id);
        }
        fn size(&self, id: u32) -> Option<(u32, u32)> {
            self.0.get(&id).copied()
        }
    }

    fn marks(out: &[u8]) -> Vec<ImageMark> {
        let text = String::from_utf8_lossy(out);
        text.split(IMAGE_URI)
            .skip(1)
            .filter_map(|rest| {
                ImageMark::parse(&format!("{IMAGE_URI}{}", rest.split('\x1b').next()?))
            })
            .collect()
    }

    #[test]
    fn sixel_decoding() {
        // Raster 3x6; red register 1; a full column, then "!2" repeats a top-pixel sixel.
        let (w, h, rgba) = decode_sixel(b"\"1;1;3;6#1;2;100;0;0#1~!2@", true).unwrap();
        assert_eq!((w, h), (3, 6));
        assert_eq!(&rgba[0..4], &[255, 0, 0, 255]); // (0,0) red
        assert_eq!(&rgba[(5 * 3) * 4..(5 * 3) * 4 + 4], &[255, 0, 0, 255]); // (0,5) red
        assert_eq!(&rgba[4..8], &[255, 0, 0, 255]); // (1,0) red
        assert_eq!(&rgba[(3 + 1) * 4 + 3], &0); // (1,1) transparent
        // Without raster attributes the size comes from the data; "-" starts the next band.
        let (w, h, rgba) = decode_sixel(b"#0;2;0;0;100#1;2;100;0;0#1@~-~", false).unwrap();
        assert_eq!((w, h), (2, 12));
        // Unpainted pixel (0, 1) uses redefined register 0 (blue), not default black.
        assert_eq!(&rgba[2 * 4..2 * 4 + 4], &[0, 0, 255, 255]);
        assert!(decode_sixel(b"", false).is_none());
    }

    #[test]
    fn sixel_placement() {
        let mut graphics = Graphics::default();
        let mut store = MemoryStore::default();
        let mut out = Vec::new();
        graphics.sixel(
            b"0;1",
            b"\"1;1;20;30#1;2;0;100;0!20~-!20~-!20~-!20~-!20~",
            (10, 16),
            &mut store,
            &mut out,
        );
        let mark = marks(&out)[0];
        assert_eq!(
            (mark.width, mark.height, mark.columns, mark.rows),
            (20, 30, 2, 2)
        );
        assert!(out.ends_with(b"\x08\n\n\r"));
        assert!(store.size(mark.id).is_some());
        graphics.clear_store(&mut store);
        assert!(store.0.is_empty());
    }

    #[test]
    fn kitty_transmit_display_chunks_and_replies() {
        let mut graphics = Graphics::default();
        let mut store = MemoryStore::default();
        let (mut out, mut reply) = (Vec::new(), Vec::new());
        let rgba = base64::engine::general_purpose::STANDARD.encode([255u8; 2 * 2 * 4]);
        let (first, second) = rgba.split_at(8);
        graphics.kitty(
            format!("a=T,f=32,s=2,v=2,i=7,m=1;{first}").as_bytes(),
            (10, 20),
            &mut store,
            &mut out,
            &mut reply,
        );
        assert!(out.is_empty() && reply.is_empty());
        graphics.kitty(
            format!("m=0;{second}").as_bytes(),
            (10, 20),
            &mut store,
            &mut out,
            &mut reply,
        );
        let mark = marks(&out)[0];
        assert_eq!((mark.columns, mark.rows, mark.fit), (1, 1, false));
        assert_eq!(reply, b"\x1b_Gi=7;OK\x1b\\");
        assert!(out.ends_with(b"\x08\x1b[1C"));

        // A query answers without keeping anything; quiet commands don't answer.
        reply.clear();
        let png = base64::engine::general_purpose::STANDARD.encode(b"\x89PNG....");
        graphics.kitty(
            format!("a=q,i=31,f=100;{png}").as_bytes(),
            (10, 20),
            &mut store,
            &mut out,
            &mut reply,
        );
        assert_eq!(reply, b"\x1b_Gi=31;OK\x1b\\");
        let before = store.0.len();
        reply.clear();
        out.clear();
        graphics.kitty(
            format!("a=T,f=100,q=2,c=4,r=3;{png}").as_bytes(),
            (10, 20),
            &mut store,
            &mut out,
            &mut reply,
        );
        assert!(reply.is_empty());
        assert_eq!(store.0.len(), before + 1);
        let mark = marks(&out)[0];
        assert_eq!((mark.columns, mark.rows, mark.fit), (4, 3, true));

        // Transmit now, show later.
        out.clear();
        reply.clear();
        graphics.kitty(
            format!("a=t,f=100,i=40;{png}").as_bytes(),
            (10, 20),
            &mut store,
            &mut out,
            &mut reply,
        );
        assert!(out.is_empty());
        graphics.kitty(b"a=p,i=40,q=1", (10, 20), &mut store, &mut out, &mut reply);
        assert_eq!(marks(&out)[0].height, 20);
        graphics.kitty(
            b"a=p,i=41",
            (10, 20),
            &mut store,
            &mut Vec::new(),
            &mut reply,
        );
        assert!(reply.ends_with(b"ENOENT:no such image\x1b\\"));

        // An abandoned chunked upload is discarded when a new command arrives.
        reply.clear();
        graphics.kitty(
            b"a=T,f=100,i=50,m=1;AAAA",
            (10, 20),
            &mut store,
            &mut Vec::new(),
            &mut reply,
        );
        graphics.kitty(
            format!("a=q,i=51,f=100;{png}").as_bytes(),
            (10, 20),
            &mut store,
            &mut Vec::new(),
            &mut reply,
        );
        assert_eq!(reply, b"\x1b_Gi=51;OK\x1b\\");

        // Errors are reported; deleting removes this terminal's images.
        reply.clear();
        graphics.kitty(
            b"a=T,f=32,s=5,v=5,i=9;AAAA",
            (10, 20),
            &mut store,
            &mut Vec::new(),
            &mut reply,
        );
        assert!(reply.starts_with(b"\x1b_Gi=9;EINVAL"));
        assert!(graphics.kitty(
            b"a=d,d=A",
            (10, 20),
            &mut store,
            &mut Vec::new(),
            &mut Vec::new()
        ));
        assert!(store.0.is_empty());
    }

    #[test]
    fn marks_round_trip() {
        let mark = ImageMark {
            id: 12,
            columns: 3,
            rows: 4,
            width: 30,
            height: 64,
            fit: true,
        };
        assert_eq!(ImageMark::parse(&mark.uri()), Some(mark));
        assert!(ImageMark::parse("tenebraetermy-image:x").is_none());
    }
}
