//! The meshes' one lattice, and the fields over it: where a layer can have
//! vertices, which of them its image covers, and the coarse maps the hair's
//! weights read (the body's coverage, which hair hangs from the head).
//! A direct port of the player's `parts.ts` (latticeBox, fieldAt, blurField,
//! coverField, hangingCells, hangsAt) and `puppet.ts` (alphaGrid, bodyCoverOf,
//! hairHangOf).

use crate::pixels::Pixels;

/// How far a gap in the hair a twin tail's tie leaves is bridged, in face widths (`SWAY.bridge`).
pub const SWAY_BRIDGE: f64 = 0.12;
/// How far the body's coverage is blurred, in face widths (`SWAY.bodyBlur`).
pub const SWAY_BODY_BLUR: f64 = 0.25;

/// A layer's mesh lattice cell (model px): the canvas's longer side over 128, at least 6
/// (`format.ts latticeCell`).
pub fn lattice_cell(canvas: [f64; 2]) -> f64 {
    (canvas[0].max(canvas[1]) / 128.0).round().max(6.0)
}

/// The model's lattice cell: `rig.lattice` when the model pins it, else the canvas's (`latticeOf`).
pub fn lattice_of(canvas: [f64; 2], rig_lattice: Option<f64>) -> f64 {
    rig_lattice.unwrap_or_else(|| lattice_cell(canvas))
}

/// Which lattice cells a layer's images cover (`alphaGrid`): each image drawn over the layer's
/// box, a cell set when any of the texels it covers has alpha, then every cell beside a set one.
///
/// The web player scales the images into a `cols` × `rows` canvas with the browser's smoothing;
/// a cell's share of the image is the same rect either way, and the one-cell dilation is what
/// covers the smoothing's reach past a cell's edge.
pub fn alpha_grid(images: &[&Pixels], cols: usize, rows: usize, ox: f64, oy: f64, w: f64, h: f64) -> Vec<u8> {
    let mut occ = vec![0u8; cols * rows];
    for (r, row) in occ.chunks_mut(cols).enumerate() {
        for (c, cell) in row.iter_mut().enumerate() {
            // The cell's rect in the image: the browser's smoothing spreads a little past it, and
            // the one-cell dilation below is what covers that.
            let (u0, u1) = ((c as f64 - ox) / w, (c as f64 + 1.0 - ox) / w);
            let (v0, v1) = ((r as f64 - oy) / h, (r as f64 + 1.0 - oy) / h);
            *cell = images.iter().any(|image| {
                let (iw, ih) = (image.width, image.height);
                let (px0, px1) = ((u0.max(0.0) * iw as f64) as usize, ((u1.min(1.0) * iw as f64) as usize).min(iw as usize));
                let (py0, py1) = ((v0.max(0.0) * ih as f64) as usize, ((v1.min(1.0) * ih as f64) as usize).min(ih as usize));
                (py0..py1.max(py0 + 1).min(ih as usize)).any(|y| {
                    (px0..px1.max(px0 + 1).min(iw as usize)).any(|x| image.rgba[4 * (y * iw as usize + x) + 3] > 0)
                })
            }) as u8;
        }
    }
    let mut out = occ.clone();
    for r in 0..rows {
        for c in 0..cols {
            if occ[r * cols + c] != 0 {
                continue;
            }
            'cell: for dr in -1i64..=1 {
                for dq in -1i64..=1 {
                    let (rr, qq) = (r as i64 + dr, c as i64 + dq);
                    if rr >= 0
                        && rr < rows as i64
                        && qq >= 0
                        && qq < cols as i64
                        && occ[rr as usize * cols + qq as usize] != 0
                    {
                        out[r * cols + c] = 1;
                        break 'cell;
                    }
                }
            }
        }
    }
    out
}

/// A coverage map of the canvas: cells `g` model px wide, `w` × `h` of them, values 0-1 (`Field`).
#[derive(Debug, Clone)]
pub struct Field {
    pub g: f64,
    pub w: usize,
    pub h: usize,
    pub a: Vec<f32>,
}

/// The field at model point `(x, y)`, bilinear; 0 without one (`fieldAt`).
pub fn field_at(field: Option<&Field>, x: f64, y: f64) -> f32 {
    let Some(field) = field else { return 0.0 };
    let fx = (x / field.g - 0.5).clamp(0.0, field.w as f64 - 1.0);
    let fy = (y / field.g - 0.5).clamp(0.0, field.h as f64 - 1.0);
    let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(field.w - 1), (y0 + 1).min(field.h - 1));
    let (u, v) = (fx - x0 as f64, fy - y0 as f64);
    let at = |xx: usize, yy: usize| field.a[yy * field.w + xx];
    (at(x0, y0) * (1.0 - u) as f32 + at(x1, y0) * u as f32) * (1.0 - v) as f32
        + (at(x0, y1) * (1.0 - u) as f32 + at(x1, y1) * u as f32) * v as f32
}

/// A box blur of radius `r` cells, rows then columns, twice (close to a Gaussian); values stay
/// within those given (`blurField`).
pub fn blur_field(a: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut cur = a.to_vec();
    for _ in 0..2 {
        let mut columns = vec![0.0f32; cur.len()];
        for y in 0..h {
            for x in 0..w {
                let (lo, hi) = (x.saturating_sub(r), (x + r).min(w - 1));
                let (sum, n) = ((lo..=hi).map(|k| cur[y * w + k]).sum::<f32>(), hi - lo + 1);
                columns[y * w + x] = sum / n as f32;
            }
        }
        let mut rows = vec![0.0f32; cur.len()];
        for x in 0..w {
            for y in 0..h {
                let (lo, hi) = (y.saturating_sub(r), (y + r).min(h - 1));
                let (sum, n) = ((lo..=hi).map(|k| columns[k * w + x]).sum::<f32>(), hi - lo + 1);
                rows[y * w + x] = sum / n as f32;
            }
        }
        cur = rows;
    }
    cur
}

/// The body's coverage, coarse (a cell a sixteenth of the face wide) and blurred
/// `SWAY_BODY_BLUR` face widths (`coverField`), from the body layer's alpha (`bodyCoverOf`).
pub fn cover_field(g: f64, w: usize, h: usize, alpha: Vec<f32>, face_width: f64) -> Field {
    let r = ((SWAY_BODY_BLUR * face_width) / g).round().max(1.0) as usize;
    Field { g, w, h, a: blur_field(&alpha, w, h, r) }
}

/// The hair layers' lattice cells that hang from the head (`Hang`): `w` × `h` from the lattice cell
/// (`ox`, `oy`), 1 = hangs.
#[derive(Debug, Clone)]
pub struct Hang {
    pub ox: i64,
    pub oy: i64,
    pub w: usize,
    pub h: usize,
    pub r: Vec<u8>,
}

/// Which lattice cells hang from the head (`hangingCells`): flood-filled from those in the first
/// `seed` rows (above the neck), across gaps of up to `bridge` cells.
pub fn hanging_cells(cells: &[u8], w: usize, h: usize, seed: i64, bridge: i64) -> Vec<u8> {
    let mut out = vec![0u8; w * h];
    let mut stack = Vec::new();
    let b = bridge.max(0) as usize;
    let widened = widen(cells, w, h, b, 1, w);
    let bridged = widen(&widened, h, w, b, w, 1);
    for i in 0..(seed.max(0) as usize * w).min(h * w) {
        if cells[i] != 0 {
            out[i] = 1;
            stack.push(i);
        }
    }
    while let Some(i) = stack.pop() {
        let x = i % w;
        let y = (i - x) / w;
        let neighbours = [
            (x > 0).then(|| i - 1),
            (x < w - 1).then(|| i + 1),
            (y > 0).then(|| i - w),
            (y < h - 1).then(|| i + w),
        ];
        for j in neighbours.into_iter().flatten() {
            if bridged[j] != 0 && out[j] == 0 {
                out[j] = 1;
                stack.push(j);
            }
        }
    }
    out
}

/// Each cell set where a cell within `b` of it along a line is (`widen`): `n` lines of `len` cells,
/// `step` apart along a line and `across` between lines.
fn widen(src: &[u8], len: usize, n: usize, b: usize, step: usize, across: usize) -> Vec<u8> {
    let mut out = vec![0u8; src.len()];
    for l in 0..n {
        let o = l * across;
        let mut count = 0u32;
        for k in 0..=b.min(len - 1) {
            count += src[o + k * step] as u32;
        }
        for k in 0..len {
            if count > 0 {
                out[o + k * step] = 1;
            }
            let add = k + b + 1;
            if add < len {
                count += src[o + add * step] as u32;
            }
            if k >= b {
                count -= src[o + (k - b) * step] as u32;
            }
        }
    }
    out
}

/// Whether the lattice point `(gx, gy)` borders a cell of the hair that hangs from the head; all of
/// it does without a map (`hangsAt`).
pub fn hangs_at(hang: Option<&Hang>, gx: f64, gy: f64) -> bool {
    let Some(hang) = hang else { return true };
    for dy in [-1.0, 0.0] {
        for dx in [-1.0, 0.0] {
            let x = gx + dx - hang.ox as f64;
            let y = gy + dy - hang.oy as f64;
            if x >= 0.0 && y >= 0.0 && x < hang.w as f64 && y < hang.h as f64 && hang.r[y as usize * hang.w + x as usize] != 0 {
                return true;
            }
        }
    }
    false
}

/// Minimal base64 decoder used for keyform displacement fields and masks (`keyforms.rs`).
pub(crate) fn decode64(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut acc = 0u32;
    let mut bits = 0;
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}


#[cfg(test)]
mod tests {
    use super::*;

    fn field(w: usize, h: usize, a: Vec<f32>) -> Field {
        Field { g: 1.0, w, h, a }
    }

    #[test]
    fn a_cell_outside_the_image_is_empty() {
        let pixels = Pixels {
            width: 4,
            height: 4,
            rgba: vec![255u8; 4 * 4 * 4],
        };
        let images = [&pixels];
        // The image covers the first half of a 4-cell row: the third cell is the dilation's.
        let occ = alpha_grid(&images, 4, 1, 0.0, 0.0, 2.0, 1.0);
        assert_eq!(occ, [1, 1, 1, 0]);
    }

    #[test]
    fn a_field_is_read_bilinear_and_holds_at_its_edges() {
        let f = field(2, 2, vec![0.0, 1.0, 2.0, 3.0]);
        assert_eq!(field_at(Some(&f), 0.0, 0.0), 0.0);
        assert_eq!(field_at(Some(&f), 1.0, 1.0), 1.5); // half way between the four cells
        assert_eq!(field_at(Some(&f), 1.5, 1.5), 3.0);
        assert_eq!(field_at(Some(&f), -4.0, -4.0), 0.0);
        assert_eq!(field_at(Some(&f), 99.0, 99.0), 3.0); // held at the last cell
        assert_eq!(field_at(None, 1.0, 1.0), 0.0);
    }

    #[test]
    fn a_blur_keeps_the_values_within_those_given() {
        let a = vec![0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0];
        let blurred = blur_field(&a, 3, 3, 1);
        assert!(blurred.iter().all(|v| (0.0..=1.0).contains(v)));
        assert!(blurred[4] > 0.2 && blurred[4] < 0.8);
    }

    #[test]
    fn a_gap_of_two_cells_is_bridged_but_a_scrap_apart_is_not() {
        // 1 × 9 column with only row 0 seeded:
        // row 0 = root hair, rows 1..=2 = 2-cell gap (hair tie), row 3 = hanging hair,
        // rows 4..=7 = 4-cell gap, row 8 = disconnected scrap.
        let cells = [1u8, 0, 0, 1, 0, 0, 0, 0, 1];
        // With bridge = 0, flood fill stops at the gap; neither row 3 nor row 8 is reached.
        assert_eq!(hanging_cells(&cells, 1, 9, 1, 0), [1, 0, 0, 0, 0, 0, 0, 0, 0]);
        // With bridge = 1, the 2-cell gap is bridged to row 3, while the distant scrap at row 8 is not.
        let bridged = hanging_cells(&cells, 1, 9, 1, 1);
        assert_eq!(bridged[0], 1);
        assert_eq!(bridged[3], 1);
        assert_eq!(bridged[8], 0);
    }

    #[test]
    fn a_hang_map_takes_the_cell_beside_it() {
        let hang = Hang { ox: 1, oy: 1, w: 2, h: 2, r: vec![1, 0, 0, 0] };
        assert!(hangs_at(Some(&hang), 1.0, 1.0));
        assert!(hangs_at(Some(&hang), 2.0, 2.0)); // the point (2, 2) borders the cell (1, 1)
        assert!(!hangs_at(Some(&hang), 9.0, 9.0));
        assert!(hangs_at(None, 9.0, 9.0));
    }
}