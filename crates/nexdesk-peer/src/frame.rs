//! Picture differencing shared by every capture backend: which 64-pixel tiles changed between two BGRX frames.

pub const TILE: usize = 64;

/// Changed regions between two BGRX screens: per 64-pixel tile row, runs of adjacent changed tiles.
/// With an empty or differently sized `prev` everything is changed.
pub fn dirty_rects(
    prev: &[u8],
    cur: &[u8],
    w: usize,
    h: usize,
) -> Vec<(usize, usize, usize, usize)> {
    let full = prev.len() != cur.len();
    let mut out = Vec::new();
    let stride = w * 4;
    for ty in (0..h).step_by(TILE) {
        let th = TILE.min(h - ty);
        let mut run: Option<usize> = None;
        let flush = |start: Option<usize>, end_x: usize, out: &mut Vec<_>| {
            if let Some(sx) = start {
                out.push((sx, ty, end_x - sx, th));
            }
        };
        for tx in (0..w).step_by(TILE) {
            let tw = TILE.min(w - tx);
            let changed = full
                || (0..th).any(|r| {
                    let o = (ty + r) * stride + tx * 4;
                    prev[o..o + tw * 4] != cur[o..o + tw * 4]
                });
            match (changed, run) {
                (true, None) => run = Some(tx),
                (false, Some(_)) => {
                    flush(run.take(), tx, &mut out);
                }
                _ => {}
            }
        }
        flush(run, w, &mut out);
    }
    out
}

pub fn extract(cur: &[u8], w: usize, (x, y, rw, rh): (usize, usize, usize, usize)) -> Vec<u8> {
    let mut out = Vec::with_capacity(rw * rh * 4);
    for r in 0..rh {
        let o = ((y + r) * w + x) * 4;
        out.extend_from_slice(&cur[o..o + rw * 4]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirty_rects_find_only_what_changed() {
        let (w, h) = (200usize, 130usize);
        let a = vec![0u8; w * h * 4];
        // first frame (no previous): everything, merged into one run per tile row
        let all = dirty_rects(&[], &a, w, h);
        assert_eq!(all.len(), 3, "rows: 64 + 64 + 2 px");
        assert!(all.iter().all(|r| r.0 == 0 && r.2 == w));
        assert_eq!(all[2], (0, 128, w, 2));
        // identical frames: nothing
        assert!(dirty_rects(&a, &a, w, h).is_empty());
        // change one pixel at (70, 10): tile column 1, tile row 0
        let mut b = a.clone();
        b[(10 * w + 70) * 4] = 9;
        assert_eq!(dirty_rects(&a, &b, w, h), vec![(64, 0, 64, 64)]);
        // change pixels in tile columns 0 and 2 of row 1: two separate runs
        let mut c = a.clone();
        c[(70 * w + 3) * 4] = 1;
        c[(70 * w + 140) * 4] = 1;
        assert_eq!(
            dirty_rects(&a, &c, w, h),
            vec![(0, 64, 64, 64), (128, 64, 64, 64)]
        );
        // last partial column / row
        let mut d = a.clone();
        d[(129 * w + 199) * 4 + 1] = 5;
        assert_eq!(dirty_rects(&a, &d, w, h), vec![(192, 128, 8, 2)]);
    }

    #[test]
    fn extract_copies_the_right_pixels() {
        let w = 4;
        let cur: Vec<u8> = (0..4 * 3 * 4).map(|i| i as u8).collect();
        let e = extract(&cur, w, (1, 1, 2, 2));
        assert_eq!(e.len(), 16);
        assert_eq!(&e[..8], &cur[(w + 1) * 4..(w + 1) * 4 + 8]);
    }
}

/// Grey stripes over the shield's windows (screen rectangles, clipped to the captured `area`),
/// so a hidden window is visibly hidden rather than looking broken.
pub fn paint_masks(
    buf: &mut [u8],
    (ox, oy, w, h): (i32, i32, i32, i32),
    rects: &[(i32, i32, i32, i32)],
) {
    for &(rx, ry, rw, rh) in rects {
        // clip to the captured area, in capture coordinates
        let (x0, y0) = ((rx - ox).max(0), (ry - oy).max(0));
        let (x1, y1) = ((rx - ox + rw).min(w), (ry - oy + rh).min(h));
        for y in y0..y1 {
            for x in x0..x1 {
                let i = (y as usize * w as usize + x as usize) * 4;
                let v = if ((x + y) / 12) % 2 == 0 { 0x2a } else { 0x36 };
                if let Some(p) = buf.get_mut(i..i + 4) {
                    p.copy_from_slice(&[v, v, v, 0]);
                }
            }
        }
    }
}

/// Slow-connection picture: BGRX turned into 16 shades of grey in place. Far fewer distinct values
/// (and no colour noise) make the tile diff smaller and LZ4 several times more effective; text and
/// window edges stay readable.
pub fn economize(bgrx: &mut [u8]) {
    for p in bgrx.chunks_exact_mut(4) {
        // integer Rec. 601 luma: 0.299 R + 0.587 G + 0.114 B
        let y = (u32::from(p[2]) * 77 + u32::from(p[1]) * 150 + u32::from(p[0]) * 29) >> 8;
        let v = ((y >> 4) * 17) as u8;
        p.copy_from_slice(&[v, v, v, 0]);
    }
}

#[cfg(test)]
mod economy_tests {
    use super::*;

    #[test]
    fn grey_picture_compresses_much_better_and_keeps_contrast() {
        // a photo-like gradient with colour noise, 256 x 128
        let (w, h) = (256usize, 128usize);
        let mut seed = 7u32;
        let mut px = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let n = (seed >> 24) as u8 & 7;
                px.extend_from_slice(&[
                    (x as u8).wrapping_add(n),
                    (y as u8 * 2).wrapping_add(n),
                    200 - n,
                    0,
                ]);
            }
        }
        let full = crate::wire::pack_pixels(&px).len();
        let mut eco = px.clone();
        economize(&mut eco);
        let small = crate::wire::pack_pixels(&eco).len();
        assert!(small * 3 < full, "economy {small} bytes vs {full}");
        let mut bw = vec![255, 255, 255, 0, 0, 0, 0, 0];
        economize(&mut bw);
        assert_eq!(
            bw,
            vec![255, 255, 255, 0, 0, 0, 0, 0],
            "black and white stay"
        );
    }
}
