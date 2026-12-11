//! Procedural rendering of box-drawing (U+2500..U+257F) and block elements (U+2580..U+259F).
//!
//! Font glyphs for these rarely fill the cell exactly, which leaves gaps between rows and
//! columns in TUIs. Drawing them as pixel-aligned rectangles makes borders seamless.

/// Arm weights (up, right, down, left): 0 = none, 1 = light, 2 = heavy.
/// Covers U+2500..=U+254B. Dashed variants are drawn as solid lines.
const LINES: [&[u8; 4]; 76] = [
    b"0101", b"0202", b"1010", b"2020", b"0101", b"0202", b"1010", b"2020", // 2500
    b"0101", b"0202", b"1010", b"2020", b"0110", b"0210", b"0120", b"0220", // 2508
    b"0011", b"0012", b"0021", b"0022", b"1100", b"1200", b"2100", b"2200", // 2510
    b"1001", b"1002", b"2001", b"2002", b"1110", b"1210", b"2110", b"1120", // 2518
    b"2120", b"2210", b"1220", b"2220", b"1011", b"1012", b"2011", b"1021", // 2520
    b"2021", b"2012", b"1022", b"2022", b"0111", b"0112", b"0211", b"0212", // 2528
    b"0121", b"0122", b"0221", b"0222", b"1101", b"1102", b"1201", b"1202", // 2530
    b"2101", b"2102", b"2201", b"2202", b"1111", b"1112", b"1211", b"1212", // 2538
    b"2111", b"1121", b"2121", b"2112", b"2211", b"1122", b"1221", b"2212", // 2540
    b"1222", b"2122", b"2221", b"2222", // 2548
];

fn arms(c: char) -> Option<[u8; 4]> {
    let cp = c as u32;
    let spec: &[u8; 4] = match cp {
        0x2500..=0x254B => LINES[(cp - 0x2500) as usize],
        0x254C | 0x254D => [b"0101", b"0202"][(cp - 0x254C) as usize],
        0x254E | 0x254F => [b"1010", b"2020"][(cp - 0x254E) as usize],
        // Rounded corners, drawn square.
        0x256D => b"0110",
        0x256E => b"0011",
        0x256F => b"1001",
        0x2570 => b"1100",
        0x2574..=0x257F => [
            b"0001", b"1000", b"0100", b"0010", b"0002", b"2000", b"0200", b"0020", b"0201",
            b"1020", b"0102", b"2010",
        ][(cp - 0x2574) as usize],
        _ => return None,
    };
    Some(spec.map(|b| b - b'0'))
}

/// Emits rectangles `(x, y, width, height, alpha)` for the character, if it is handled.
pub(crate) fn draw(
    c: char,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    stroke: f32,
    mut rect: impl FnMut(f32, f32, f32, f32, f32),
) -> bool {
    if let Some([up, right, down, left]) = arms(c) {
        let light = stroke.round().max(1.0);
        let thickness = |weight: u8| match weight {
            0 => 0.0,
            1 => light,
            _ => (light * 2.0).max(light + 1.0),
        };
        // Snap cell bounds and center to integer device pixels so strokes never wobble across
        // fractional column widths and adjacent cells join seamlessly.
        let x0 = x.round();
        let x1 = (x + w).round();
        let y0 = y.round();
        let y1 = (y + h).round();
        let cx = ((x0 + x1) * 0.5).floor();
        let cy = ((y0 + y1) * 0.5).floor();

        // Each axis extends to meet the perpendicular axis's actual thickness (avoiding overhang on
        // mixed light/heavy corners like ┕ and ┍).
        let v_thick = thickness(up.max(down));
        let h_thick = thickness(left.max(right));
        let (v_lo, v_hi) = if v_thick > 0.0 {
            ((v_thick / 2.0).floor(), (v_thick / 2.0).ceil())
        } else {
            let t = thickness(left.max(right));
            ((t / 2.0).floor(), (t / 2.0).ceil())
        };
        let (h_lo, h_hi) = if h_thick > 0.0 {
            ((h_thick / 2.0).floor(), (h_thick / 2.0).ceil())
        } else {
            let t = thickness(up.max(down));
            ((t / 2.0).floor(), (t / 2.0).ceil())
        };

        let horizontal =
            |rect: &mut dyn FnMut(f32, f32, f32, f32, f32), ax0: f32, ax1: f32, wt: u8| {
                let t = thickness(wt);
                rect(ax0, cy - (t / 2.0).floor(), ax1 - ax0, t, 1.0);
            };
        let vertical =
            |rect: &mut dyn FnMut(f32, f32, f32, f32, f32), ay0: f32, ay1: f32, wt: u8| {
                let t = thickness(wt);
                rect(cx - (t / 2.0).floor(), ay0, t, ay1 - ay0, 1.0);
            };

        // Merge collinear equal-weight arms (e.g. ─, │, ┼) into a single quad.
        if left > 0 && left == right {
            horizontal(&mut rect, x0, x1, left);
        } else {
            if left > 0 {
                horizontal(&mut rect, x0, cx + v_hi, left);
            }
            if right > 0 {
                horizontal(&mut rect, cx - v_lo, x1, right);
            }
        }
        if up > 0 && up == down {
            vertical(&mut rect, y0, y1, up);
        } else {
            if up > 0 {
                vertical(&mut rect, y0, cy + h_hi, up);
            }
            if down > 0 {
                vertical(&mut rect, cy - h_lo, y1, down);
            }
        }
        return true;
    }

    // Fractional rectangle helper: coordinates in cell fractions, snapped to pixels.
    let mut frac = |x0: f32, y0: f32, x1: f32, y1: f32, alpha: f32| {
        let (px0, px1) = ((x + w * x0).round(), (x + w * x1).round());
        let (py0, py1) = ((y + h * y0).round(), (y + h * y1).round());
        rect(px0, py0, px1 - px0, py1 - py0, alpha);
    };

    let cp = c as u32;
    match cp {
        0x2580 => frac(0.0, 0.0, 1.0, 0.5, 1.0),
        0x2581..=0x2588 => {
            let eighths = (cp - 0x2580) as f32;
            frac(0.0, 1.0 - eighths / 8.0, 1.0, 1.0, 1.0);
        }
        0x2589..=0x258F => {
            let eighths = (0x2590 - cp) as f32;
            frac(0.0, 0.0, eighths / 8.0, 1.0, 1.0);
        }
        0x2590 => frac(0.5, 0.0, 1.0, 1.0, 1.0),
        0x2591 => frac(0.0, 0.0, 1.0, 1.0, 0.25),
        0x2592 => frac(0.0, 0.0, 1.0, 1.0, 0.5),
        0x2593 => frac(0.0, 0.0, 1.0, 1.0, 0.75),
        0x2594 => frac(0.0, 0.0, 1.0, 0.125, 1.0),
        0x2595 => frac(0.875, 0.0, 1.0, 1.0, 1.0),
        0x2596..=0x259F => {
            // Quadrants as bits: upper-left, upper-right, lower-left, lower-right.
            const QUADS: [u8; 10] = [
                0b0010, 0b0001, 0b1000, 0b1011, 0b1001, 0b1110, 0b1101, 0b0100, 0b0110, 0b0111,
            ];
            let q = QUADS[(cp - 0x2596) as usize];
            if q & 0b1000 != 0 {
                frac(0.0, 0.0, 0.5, 0.5, 1.0);
            }
            if q & 0b0100 != 0 {
                frac(0.5, 0.0, 1.0, 0.5, 1.0);
            }
            if q & 0b0010 != 0 {
                frac(0.0, 0.5, 0.5, 1.0, 1.0);
            }
            if q & 0b0001 != 0 {
                frac(0.5, 0.5, 1.0, 1.0, 1.0);
            }
        }
        _ => return false,
    }
    true
}
