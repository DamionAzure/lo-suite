//! A JPEG decoder: baseline and extended-sequential (8-bit, Huffman) files, which is nearly every JPEG photo and
//! texture. Handles grayscale and colour (YCbCr, or RGB with an Adobe marker), any chroma subsampling (4:4:4,
//! 4:2:2, 4:2:0, ...), restart markers, and multi-scan files.
//!
//! Not supported, with a message saying so: progressive JPEG (re-save it as baseline), arithmetic coding, lossless
//! and 12-bit files, and CMYK. Chroma stored at lower resolution is smoothed back up with a triangle filter, the
//! same idea as libjpeg's, so colours match other decoders to within a few levels.

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45,
    38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

#[derive(Clone)]
struct Huff {
    /// For each code length 1..=16: the smallest code, the largest code (-1 if none) and the index of its symbol.
    min_code: [i32; 17],
    max_code: [i32; 18],
    val_ptr: [i32; 17],
    symbols: Vec<u8>,
}

impl Huff {
    fn new(counts: &[u8; 16], symbols: Vec<u8>) -> Result<Huff, String> {
        let total: usize = counts.iter().map(|c| *c as usize).sum();
        if total != symbols.len() || total > 256 {
            return Err("bad Huffman table".into());
        }
        let mut h = Huff { min_code: [0; 17], max_code: [-1; 18], val_ptr: [0; 17], symbols };
        let (mut code, mut k) = (0i32, 0i32);
        for len in 1..=16 {
            let n = counts[len - 1] as i32;
            h.val_ptr[len] = k;
            h.min_code[len] = code;
            if n > 0 {
                code += n;
                k += n;
                h.max_code[len] = code - 1;
            }
            code <<= 1;
        }
        h.max_code[17] = i32::MAX;
        Ok(h)
    }
}

struct Component {
    id: u8,
    h: usize,
    v: usize,
    tq: usize,
    /// Decoded samples, padded to whole blocks.
    plane: Vec<u8>,
    stride: usize,
    blocks_w: usize,
    blocks_h: usize,
    dc_pred: i32,
}

struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
    acc: u32,
    n: u32,
    /// Set when a marker was reached: the rest of the scan reads as zeros.
    hit_marker: bool,
}

impl Bits<'_> {
    fn fill(&mut self) {
        while self.n <= 24 {
            let byte = if self.hit_marker || self.pos >= self.d.len() {
                0
            } else {
                let b = self.d[self.pos];
                if b == 0xFF {
                    match self.d.get(self.pos + 1) {
                        Some(0) => {
                            self.pos += 2;
                            0xFF
                        }
                        _ => {
                            self.hit_marker = true;
                            0
                        }
                    }
                } else {
                    self.pos += 1;
                    b
                }
            };
            self.acc |= (byte as u32) << (24 - self.n);
            self.n += 8;
        }
    }
    fn bit(&mut self) -> u32 {
        if self.n == 0 {
            self.fill();
        }
        let b = self.acc >> 31;
        self.acc <<= 1;
        self.n -= 1;
        b
    }
    fn bits(&mut self, count: u32) -> i32 {
        if count == 0 {
            return 0;
        }
        if self.n < count {
            self.fill();
        }
        let v = self.acc >> (32 - count);
        self.acc <<= count;
        self.n -= count;
        v as i32
    }
    fn decode(&mut self, h: &Huff) -> Result<u8, String> {
        let mut code = 0i32;
        for len in 1..=16 {
            code = (code << 1) | self.bit() as i32;
            if h.max_code[len] >= 0 && code <= h.max_code[len] && code >= h.min_code[len] {
                let idx = (h.val_ptr[len] + code - h.min_code[len]) as usize;
                return h.symbols.get(idx).copied().ok_or_else(|| "bad Huffman code".to_string());
            }
        }
        Err("bad Huffman code in the image data".into())
    }
    /// Throw away the bits left in the current byte and find the next restart marker.
    fn restart(&mut self) {
        self.acc = 0;
        self.n = 0;
        // after a marker was seen `pos` still points at the 0xFF
        let mut p = self.pos;
        while p + 1 < self.d.len() {
            if self.d[p] == 0xFF && (0xD0..=0xD7).contains(&self.d[p + 1]) {
                self.pos = p + 2;
                self.hit_marker = false;
                return;
            }
            if self.d[p] == 0xFF && self.d[p + 1] != 0 && self.d[p + 1] != 0xFF {
                break; // some other marker: the scan is over
            }
            p += 1;
        }
        self.pos = p;
    }
}

fn extend(v: i32, t: u32) -> i32 {
    if t == 0 {
        0
    } else if v < (1 << (t - 1)) {
        v - (1 << t) + 1
    } else {
        v
    }
}

/// A separable floating-point inverse DCT: coefficients (dequantised, natural order) to 8x8 samples.
fn idct(coef: &[f32; 64], out: &mut [u8], stride: usize, cos: &[[f32; 8]; 8]) {
    let mut tmp = [0f32; 64];
    for u in 0..8 {
        // columns first: for each column u of coefficients, transform over v
        for y in 0..8 {
            let mut s = 0.0;
            for v in 0..8 {
                s += coef[v * 8 + u] * cos[y][v];
            }
            tmp[y * 8 + u] = s;
        }
    }
    for y in 0..8 {
        for x in 0..8 {
            let mut s = 0.0;
            for u in 0..8 {
                s += tmp[y * 8 + u] * cos[x][u];
            }
            out[y * stride + x] = (s + 128.5).clamp(0.0, 255.0) as u8;
        }
    }
}

fn cos_table() -> [[f32; 8]; 8] {
    let mut t = [[0f32; 8]; 8];
    for (x, row) in t.iter_mut().enumerate() {
        for (u, c) in row.iter_mut().enumerate() {
            let cu = if u == 0 { (0.5f32).sqrt() } else { 1.0 };
            *c = 0.5 * cu * ((2 * x + 1) as f32 * u as f32 * std::f32::consts::PI / 16.0).cos();
        }
    }
    t
}

/// Decode a JPEG into (width, height, RGBA bytes).
pub fn decode(data: &[u8]) -> Result<(usize, usize, Vec<u8>), String> {
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return Err("not a JPEG file".into());
    }
    let mut qt: [[u16; 64]; 4] = [[1; 64]; 4];
    let mut dc: [Option<Huff>; 4] = [None, None, None, None];
    let mut ac: [Option<Huff>; 4] = [None, None, None, None];
    let mut comps: Vec<Component> = vec![];
    let (mut width, mut height) = (0usize, 0usize);
    let (mut hmax, mut vmax) = (1usize, 1usize);
    let (mut mcus_x, mut mcus_y) = (0usize, 0usize);
    let mut restart_interval = 0usize;
    let mut adobe_transform: Option<u8> = None;
    let mut scans = 0;
    let cos = cos_table();
    let mut p = 2;
    loop {
        // find the next marker
        while p < data.len() && data[p] != 0xFF {
            p += 1;
        }
        while p < data.len() && data[p] == 0xFF {
            p += 1;
        }
        if p >= data.len() {
            break;
        }
        let marker = data[p];
        p += 1;
        if marker == 0xD9 {
            break;
        }
        if marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            continue;
        }
        if p + 2 > data.len() {
            return Err("the JPEG is cut short".into());
        }
        let len = u16::from_be_bytes([data[p], data[p + 1]]) as usize;
        if len < 2 || p + len > data.len() {
            return Err("the JPEG is cut short".into());
        }
        let seg = &data[p + 2..p + len];
        match marker {
            0xDB => {
                let mut s = seg;
                while !s.is_empty() {
                    let (pq, tq) = (s[0] >> 4, (s[0] & 15) as usize);
                    let size = if pq == 0 { 64 } else { 128 };
                    if tq > 3 || s.len() < 1 + size {
                        return Err("bad quantisation table".into());
                    }
                    for i in 0..64 {
                        qt[tq][ZIGZAG[i]] = if pq == 0 { s[1 + i] as u16 } else { u16::from_be_bytes([s[1 + 2 * i], s[2 + 2 * i]]) };
                    }
                    s = &s[1 + size..];
                }
            }
            0xC4 => {
                let mut s = seg;
                while s.len() >= 17 {
                    let (class, id) = (s[0] >> 4, (s[0] & 15) as usize);
                    let mut counts = [0u8; 16];
                    counts.copy_from_slice(&s[1..17]);
                    let n: usize = counts.iter().map(|c| *c as usize).sum();
                    if id > 3 || s.len() < 17 + n {
                        return Err("bad Huffman table".into());
                    }
                    let h = Huff::new(&counts, s[17..17 + n].to_vec())?;
                    if class == 0 { dc[id] = Some(h) } else { ac[id] = Some(h) }
                    s = &s[17 + n..];
                }
            }
            0xDD => {
                if seg.len() >= 2 {
                    restart_interval = u16::from_be_bytes([seg[0], seg[1]]) as usize;
                }
            }
            0xEE => {
                if seg.len() >= 12 && &seg[0..5] == b"Adobe" {
                    adobe_transform = Some(seg[11]);
                }
            }
            0xC0 | 0xC1 => {
                if !comps.is_empty() {
                    return Err("more than one frame header".into());
                }
                if seg.len() < 6 || seg[0] != 8 {
                    return Err("only 8-bit JPEG files are supported".into());
                }
                height = u16::from_be_bytes([seg[1], seg[2]]) as usize;
                width = u16::from_be_bytes([seg[3], seg[4]]) as usize;
                let n = seg[5] as usize;
                if width == 0 || height == 0 {
                    return Err("the JPEG has no size (or a DNL marker, which is not supported)".into());
                }
                if width * height > 100_000_000 {
                    return Err("the JPEG is too large".into());
                }
                if !(n == 1 || n == 3) {
                    return Err(format!("{n}-component JPEG files (CMYK) are not supported"));
                }
                if seg.len() < 6 + 3 * n {
                    return Err("bad frame header".into());
                }
                for c in 0..n {
                    let b = &seg[6 + 3 * c..9 + 3 * c];
                    let (h, v) = ((b[1] >> 4) as usize, (b[1] & 15) as usize);
                    if !(1..=4).contains(&h) || !(1..=4).contains(&v) || b[2] > 3 {
                        return Err("bad component sampling".into());
                    }
                    comps.push(Component { id: b[0], h, v, tq: b[2] as usize, plane: vec![], stride: 0, blocks_w: 0, blocks_h: 0, dc_pred: 0 });
                }
                hmax = comps.iter().map(|c| c.h).max().unwrap_or(1);
                vmax = comps.iter().map(|c| c.v).max().unwrap_or(1);
                mcus_x = width.div_ceil(8 * hmax);
                mcus_y = height.div_ceil(8 * vmax);
                for c in &mut comps {
                    c.blocks_w = mcus_x * c.h;
                    c.blocks_h = mcus_y * c.v;
                    c.stride = c.blocks_w * 8;
                    c.plane = vec![0; c.stride * c.blocks_h * 8];
                }
            }
            0xC2 | 0xC6 | 0xCA | 0xCE => return Err("progressive JPEG files are not supported; re-save the image as a baseline JPEG".into()),
            0xC3 | 0xC5 | 0xC7 | 0xC9 | 0xCB | 0xCD | 0xCF => return Err("this kind of JPEG (lossless or arithmetic-coded) is not supported".into()),
            0xDA => {
                if comps.is_empty() {
                    return Err("the image data comes before the frame header".into());
                }
                let ns = *seg.first().ok_or("bad scan header")? as usize;
                if ns == 0 || ns > comps.len() || seg.len() < 1 + 2 * ns + 3 {
                    return Err("bad scan header".into());
                }
                let mut scan: Vec<(usize, usize, usize)> = vec![]; // component index, dc table, ac table
                for k in 0..ns {
                    let (cid, t) = (seg[1 + 2 * k], seg[2 + 2 * k]);
                    let ci = comps.iter().position(|c| c.id == cid).ok_or("a scan names an unknown component")?;
                    scan.push((ci, (t >> 4) as usize & 3, (t & 15) as usize & 3));
                }
                let scan_start = p + len;
                let end = decode_scan(data, scan_start, &mut comps, &scan, &dc, &ac, &qt, restart_interval, (mcus_x, mcus_y), (width, height), &cos)?;
                scans += 1;
                p = end;
                continue;
            }
            _ => {}
        }
        p += len;
    }
    if comps.is_empty() || scans == 0 {
        return Err("the JPEG has no image data".into());
    }
    // colour conversion and upsampling
    let mut rgba = vec![255u8; width * height * 4];
    let rgb_direct = comps.len() == 3 && (adobe_transform == Some(0) || (comps[0].id == b'R' && comps[1].id == b'G' && comps[2].id == b'B'));
    for y in 0..height {
        for x in 0..width {
            // chroma that is stored at lower resolution is smoothed back up (a triangle filter, like libjpeg's
            // "fancy upsampling"); full-resolution planes are read exactly
            let sample = |c: &Component| -> f32 {
                if c.h == hmax && c.v == vmax {
                    return c.plane[y * c.stride + x] as f32;
                }
                let (cw, ch) = ((width * c.h).div_ceil(hmax), (height * c.v).div_ceil(vmax));
                let fx = ((x as f32 + 0.5) * c.h as f32 / hmax as f32 - 0.5).max(0.0);
                let fy = ((y as f32 + 0.5) * c.v as f32 / vmax as f32 - 0.5).max(0.0);
                let (x0, y0) = ((fx as usize).min(cw - 1), (fy as usize).min(ch - 1));
                let (x1, y1) = ((x0 + 1).min(cw - 1), (y0 + 1).min(ch - 1));
                let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
                let at = |sx: usize, sy: usize| c.plane[sy * c.stride + sx] as f32;
                let top = at(x0, y0) * (1.0 - tx) + at(x1, y0) * tx;
                let bottom = at(x0, y1) * (1.0 - tx) + at(x1, y1) * tx;
                top * (1.0 - ty) + bottom * ty
            };
            let o = (y * width + x) * 4;
            if comps.len() == 1 {
                let g = sample(&comps[0]) as u8;
                rgba[o..o + 3].copy_from_slice(&[g, g, g]);
            } else {
                let (a, b, c) = (sample(&comps[0]), sample(&comps[1]), sample(&comps[2]));
                let px = if rgb_direct {
                    [a, b, c]
                } else {
                    [a + 1.402 * (c - 128.0), a - 0.344_136 * (b - 128.0) - 0.714_136 * (c - 128.0), a + 1.772 * (b - 128.0)]
                };
                for k in 0..3 {
                    rgba[o + k] = (px[k] + 0.5).clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    Ok((width, height, rgba))
}

#[allow(clippy::too_many_arguments)]
fn decode_scan(
    data: &[u8],
    start: usize,
    comps: &mut [Component],
    scan: &[(usize, usize, usize)],
    dc: &[Option<Huff>; 4],
    ac: &[Option<Huff>; 4],
    qt: &[[u16; 64]; 4],
    restart_interval: usize,
    (mcus_x, mcus_y): (usize, usize),
    (width, height): (usize, usize),
    cos: &[[f32; 8]; 8],
) -> Result<usize, String> {
    let mut bits = Bits { d: data, pos: start, acc: 0, n: 0, hit_marker: false };
    for &(ci, _, _) in scan {
        comps[ci].dc_pred = 0;
    }
    // a scan with one component walks that component's own blocks; several are interleaved MCU by MCU
    let (cols, rows) = if scan.len() == 1 {
        let c = &comps[scan[0].0];
        let (hmax, vmax) = (comps.iter().map(|c| c.h).max().unwrap_or(1), comps.iter().map(|c| c.v).max().unwrap_or(1));
        ((width * c.h).div_ceil(8 * hmax), (height * c.v).div_ceil(8 * vmax))
    } else {
        (mcus_x, mcus_y)
    };
    let mut mcu = 0usize;
    for row in 0..rows {
        for col in 0..cols {
            if restart_interval > 0 && mcu > 0 && mcu % restart_interval == 0 {
                bits.restart();
                for &(ci, _, _) in scan {
                    comps[ci].dc_pred = 0;
                }
            }
            mcu += 1;
            for &(ci, dt, at) in scan {
                let (dch, ach) = (dc[dt].as_ref().ok_or("a scan uses a missing Huffman table")?, ac[at].as_ref().ok_or("a scan uses a missing Huffman table")?);
                let (bh, bv) = if scan.len() == 1 { (1, 1) } else { (comps[ci].h, comps[ci].v) };
                for by in 0..bv {
                    for bx in 0..bh {
                        let mut coef = [0f32; 64];
                        let q = &qt[comps[ci].tq];
                        // DC
                        let t = bits.decode(dch)? as u32;
                        if t > 15 {
                            return Err("bad DC value".into());
                        }
                        let diff = extend(bits.bits(t), t);
                        comps[ci].dc_pred += diff;
                        coef[0] = (comps[ci].dc_pred * q[0] as i32) as f32;
                        // AC
                        let mut k = 1;
                        while k < 64 {
                            let rs = bits.decode(ach)?;
                            let (r, s) = ((rs >> 4) as usize, (rs & 15) as u32);
                            if s == 0 {
                                if r == 15 {
                                    k += 16;
                                    continue;
                                }
                                break;
                            }
                            k += r;
                            if k > 63 {
                                return Err("bad AC run".into());
                            }
                            let v = extend(bits.bits(s), s);
                            let z = ZIGZAG[k];
                            coef[z] = (v * q[z] as i32) as f32;
                            k += 1;
                        }
                        let (px, py) = ((col * bh + bx) * 8, (row * bv + by) * 8);
                        let c = &mut comps[ci];
                        if px / 8 >= c.blocks_w || py / 8 >= c.blocks_h {
                            continue; // padding blocks outside the image
                        }
                        let stride = c.stride;
                        idct(&coef, &mut c.plane[py * stride + px..], stride, cos);
                    }
                }
            }
            if bits.hit_marker && bits.n == 0 && restart_interval == 0 && (row * cols + col + 1) < rows * cols {
                // ran out of data early: keep what we have
            }
        }
    }
    // continue after the scan data: skip to the next marker that is not a restart marker
    let mut p = bits.pos;
    while p + 1 < data.len() {
        if data[p] == 0xFF && data[p + 1] != 0 && !(0xD0..=0xD7).contains(&data[p + 1]) && data[p + 1] != 0xFF {
            return Ok(p);
        }
        p += 1;
    }
    Ok(data.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> (Vec<u8>, Vec<u8>) {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/jpeg");
        (std::fs::read(dir.join(format!("{name}.jpg"))).unwrap(), std::fs::read(dir.join(format!("{name}.rgb"))).unwrap_or_default())
    }

    /// (mean absolute error, largest error) against libjpeg's decode of the same file.
    fn compare(name: &str) -> (f64, u32) {
        let (jpg, rgb) = fixture(name);
        let (w, h, px) = decode(&jpg).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((w, h), (37, 23), "{name}: odd sizes are cropped from whole blocks");
        assert_eq!(px.len(), 37 * 23 * 4);
        let (mut sum, mut worst) = (0u64, 0u32);
        for i in 0..w * h {
            assert_eq!(px[i * 4 + 3], 255);
            for k in 0..3 {
                let e = (px[i * 4 + k] as i32 - rgb[i * 3 + k] as i32).unsigned_abs();
                sum += e as u64;
                worst = worst.max(e);
            }
        }
        (sum as f64 / (w * h * 3) as f64, worst)
    }

    #[test]
    fn full_resolution_colour_matches_libjpeg_to_within_rounding() {
        for name in ["444", "restart"] {
            let (mean, worst) = compare(name);
            assert!(mean < 0.8 && worst <= 4, "{name}: mean {mean}, worst {worst}");
        }
    }

    #[test]
    fn grayscale_matches_libjpeg() {
        let (mean, worst) = compare("gray");
        assert!(mean < 0.8 && worst <= 3, "mean {mean}, worst {worst}");
    }

    #[test]
    fn subsampled_chroma_is_close_to_libjpeg() {
        // both use a triangle filter for the chroma, but the rounding differs a little at sharp colour edges
        for name in ["420", "422"] {
            let (mean, worst) = compare(name);
            assert!(mean < 1.5 && worst < 30, "{name}: mean {mean}, worst {worst}");
        }
    }

    #[test]
    fn unsupported_and_broken_files_give_messages() {
        let (prog, _) = fixture("progressive");
        assert!(decode(&prog).unwrap_err().contains("progressive"), "progressive");
        assert!(decode(b"hello").unwrap_err().contains("not a JPEG"));
        let (jpg, _) = fixture("444");
        // cut short in the middle of the image data: no panic, either an error or a (partly grey) picture
        for cut in [10, 100, 300, jpg.len() / 2, jpg.len() - 5] {
            let _ = decode(&jpg[..cut]);
        }
        // garbage bytes in the image data must not panic either
        let mut bad = jpg.clone();
        for i in (400..bad.len() - 2).step_by(7) {
            bad[i] = bad[i].wrapping_mul(31).wrapping_add(17);
        }
        let _ = decode(&bad);
    }
}
