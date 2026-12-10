//! A small PNG reader and writer, so sprite sheets can move in and out of pixel editors without
//! pulling in an image library.
//!
//! * `encode` writes 8-bit RGBA with "stored" (uncompressed) deflate blocks: big for photos, fine for sprites.
//! * `decode` reads 8-bit grey / grey+alpha / RGB / RGBA, and palette images of 1, 2, 4 or 8 bits (with `tRNS`
//!   transparency), not interlaced. It has its own inflate (stored, fixed and dynamic Huffman blocks).

const SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// PNG bytes for `w`×`h` RGBA pixels.
pub fn encode(w: usize, h: usize, rgba: &[u8]) -> Vec<u8> {
    assert_eq!(rgba.len(), w * h * 4, "rgba must be w*h*4 bytes");
    let mut raw = Vec::with_capacity(h * (w * 4 + 1));
    for row in rgba.chunks(w * 4) {
        raw.push(0); // filter: none
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65535).peekable();
    if blocks.peek().is_none() {
        z.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
    }
    while let Some(b) = blocks.next() {
        z.push(u8::from(blocks.peek().is_none()));
        z.extend_from_slice(&(b.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(b.len() as u16)).to_le_bytes());
        z.extend_from_slice(b);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = SIG.to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

// ---- inflate -----------------------------------------------------------------------------------

struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
    bit: u32,
}

impl Bits<'_> {
    fn take(&mut self, n: u32) -> Result<u32, String> {
        let mut v = 0;
        for i in 0..n {
            let byte = *self.d.get(self.pos).ok_or("compressed data ends too soon")?;
            v |= (((byte >> self.bit) & 1) as u32) << i;
            self.bit += 1;
            if self.bit == 8 {
                self.bit = 0;
                self.pos += 1;
            }
        }
        Ok(v)
    }
}

/// Canonical Huffman table: `counts[len]` codes of each length, `symbols` in code order.
struct Huff {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huff {
    fn new(lengths: &[u8]) -> Huff {
        let mut counts = [0u16; 16];
        for &l in lengths {
            counts[l as usize] += 1;
        }
        counts[0] = 0;
        let mut offs = [0u16; 16];
        for i in 1..16 {
            offs[i] = offs[i - 1] + counts[i - 1];
        }
        let mut symbols = vec![0u16; lengths.len()];
        for (s, &l) in lengths.iter().enumerate() {
            if l != 0 {
                symbols[offs[l as usize] as usize] = s as u16;
                offs[l as usize] += 1;
            }
        }
        Huff { counts, symbols }
    }

    fn decode(&self, b: &mut Bits) -> Result<u16, String> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= b.take(1)? as i32;
            let count = self.counts[len] as i32;
            if code - count < first {
                return Ok(self.symbols[(index + (code - first)) as usize]);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("bad Huffman code".into())
    }
}

const LEN_BASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEN_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

/// Inflate a zlib stream (also used for Aseprite's compressed cels).
pub(crate) fn inflate(z: &[u8], limit: usize) -> Result<Vec<u8>, String> {
    if z.len() < 2 || z[0] & 0x0f != 8 {
        return Err("not a zlib stream".into());
    }
    let mut b = Bits { d: z, pos: 2, bit: 0 };
    let mut out: Vec<u8> = Vec::new();
    loop {
        let last = b.take(1)?;
        match b.take(2)? {
            0 => {
                if b.bit != 0 {
                    b.bit = 0;
                    b.pos += 1;
                }
                let head = z.get(b.pos..b.pos + 4).ok_or("compressed data ends too soon")?;
                let len = u16::from_le_bytes([head[0], head[1]]) as usize;
                if u16::from_le_bytes([head[2], head[3]]) != !(len as u16) {
                    return Err("corrupt stored block".into());
                }
                b.pos += 4;
                out.extend_from_slice(z.get(b.pos..b.pos + len).ok_or("compressed data ends too soon")?);
                b.pos += len;
            }
            t @ (1 | 2) => {
                let (lit, dist) = if t == 1 {
                    let mut l = [8u8; 288];
                    l[144..256].fill(9);
                    l[256..280].fill(7);
                    (Huff::new(&l), Huff::new(&[5u8; 30]))
                } else {
                    let (hlit, hdist, hclen) = (b.take(5)? as usize + 257, b.take(5)? as usize + 1, b.take(4)? as usize + 4);
                    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
                    let mut cl = [0u8; 19];
                    for &o in ORDER.iter().take(hclen) {
                        cl[o] = b.take(3)? as u8;
                    }
                    let clh = Huff::new(&cl);
                    let mut lens = Vec::with_capacity(hlit + hdist);
                    while lens.len() < hlit + hdist {
                        match clh.decode(&mut b)? {
                            s @ 0..=15 => lens.push(s as u8),
                            16 => {
                                let prev = *lens.last().ok_or("bad code lengths")?;
                                lens.extend(std::iter::repeat_n(prev, 3 + b.take(2)? as usize));
                            }
                            17 => lens.extend(std::iter::repeat_n(0, 3 + b.take(3)? as usize)),
                            _ => lens.extend(std::iter::repeat_n(0, 11 + b.take(7)? as usize)),
                        }
                    }
                    if lens.len() > hlit + hdist {
                        return Err("bad code lengths".into());
                    }
                    (Huff::new(&lens[..hlit]), Huff::new(&lens[hlit..]))
                };
                loop {
                    let s = lit.decode(&mut b)? as usize;
                    if s < 256 {
                        out.push(s as u8);
                    } else if s == 256 {
                        break;
                    } else {
                        let s = s - 257;
                        if s >= 29 {
                            return Err("bad length code".into());
                        }
                        let len = LEN_BASE[s] as usize + b.take(LEN_EXTRA[s] as u32)? as usize;
                        let d = dist.decode(&mut b)? as usize;
                        if d >= 30 {
                            return Err("bad distance code".into());
                        }
                        let dist = DIST_BASE[d] as usize + b.take(DIST_EXTRA[d] as u32)? as usize;
                        if dist > out.len() {
                            return Err("bad back-reference".into());
                        }
                        for _ in 0..len {
                            out.push(out[out.len() - dist]);
                        }
                    }
                    if out.len() > limit {
                        return Err("image data is larger than the header says".into());
                    }
                }
            }
            _ => return Err("corrupt compressed data".into()),
        }
        if out.len() > limit {
            return Err("image data is larger than the header says".into());
        }
        if last == 1 {
            return Ok(out);
        }
    }
}

/// Read a PNG into `(width, height, rgba)`.
pub fn decode(bytes: &[u8]) -> Result<(usize, usize, Vec<u8>), String> {
    if bytes.len() < 8 || bytes[..8] != SIG {
        return Err("not a PNG file".into());
    }
    let (mut pos, mut hdr, mut idat, mut plte, mut trns) = (8, None, Vec::new(), Vec::new(), Vec::new());
    while pos + 8 <= bytes.len() {
        let len = u32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
        let kind = &bytes[pos + 4..pos + 8];
        let body = bytes.get(pos + 8..pos + 8 + len).ok_or("the file is cut short")?;
        match kind {
            b"IHDR" if len == 13 => hdr = Some(body.to_vec()),
            b"PLTE" => plte = body.to_vec(),
            b"tRNS" => trns = body.to_vec(),
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        pos += 12 + len;
    }
    let hdr = hdr.ok_or("no image header")?;
    let (w, h) = (u32::from_be_bytes(hdr[0..4].try_into().unwrap()) as usize, u32::from_be_bytes(hdr[4..8].try_into().unwrap()) as usize);
    let (depth, ctype, interlace) = (hdr[8] as usize, hdr[9], hdr[12]);
    if w == 0 || h == 0 || w > 16384 || h > 16384 {
        return Err(format!("unsupported image size {w}x{h}"));
    }
    if interlace != 0 {
        return Err("interlaced PNGs are not supported (save without interlacing)".into());
    }
    let channels = match ctype {
        0 => 1,
        2 => 3,
        3 => 1,
        4 => 2,
        6 => 4,
        _ => return Err("unknown colour type".into()),
    };
    let ok = match ctype {
        3 => matches!(depth, 1 | 2 | 4 | 8),
        _ => depth == 8,
    };
    if !ok {
        return Err(format!("unsupported bit depth {depth} (use 8-bit)"));
    }
    let bpp = (channels * depth).div_ceil(8); // bytes per pixel for filtering
    let stride = (w * channels * depth).div_ceil(8);
    let raw = inflate(&idat, h * (stride + 1))?;
    if raw.len() < h * (stride + 1) {
        return Err("image data is shorter than the header says".into());
    }

    // Undo the row filters.
    let mut img = vec![0u8; h * stride];
    for y in 0..h {
        let ft = raw[y * (stride + 1)];
        let src = &raw[y * (stride + 1) + 1..(y + 1) * (stride + 1)];
        for x in 0..stride {
            let a = if x >= bpp { img[y * stride + x - bpp] as i32 } else { 0 };
            let b = if y > 0 { img[(y - 1) * stride + x] as i32 } else { 0 };
            let c = if x >= bpp && y > 0 { img[(y - 1) * stride + x - bpp] as i32 } else { 0 };
            let pred = match ft {
                0 => 0,
                1 => a,
                2 => b,
                3 => (a + b) / 2,
                4 => {
                    let p = a + b - c;
                    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                    if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }
                }
                _ => return Err("bad row filter".into()),
            };
            img[y * stride + x] = src[x].wrapping_add(pred as u8);
        }
    }

    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let row = &img[y * stride..(y + 1) * stride];
        for x in 0..w {
            let px: [u8; 4] = match ctype {
                0 => [row[x], row[x], row[x], 255],
                2 => [row[x * 3], row[x * 3 + 1], row[x * 3 + 2], 255],
                4 => [row[x * 2], row[x * 2], row[x * 2], row[x * 2 + 1]],
                6 => [row[x * 4], row[x * 4 + 1], row[x * 4 + 2], row[x * 4 + 3]],
                _ => {
                    let per = 8 / depth;
                    let i = (row[x / per] >> (8 - depth * (x % per + 1))) & ((1u16 << depth) - 1) as u8;
                    let i = i as usize;
                    if i * 3 + 2 >= plte.len() {
                        return Err("a pixel uses a palette colour that is missing".into());
                    }
                    [plte[i * 3], plte[i * 3 + 1], plte[i * 3 + 2], trns.get(i).copied().unwrap_or(255)]
                }
            };
            rgba.extend_from_slice(&px);
        }
    }
    Ok((w, h, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_and_adler_known_values() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
    }

    #[test]
    fn encode_then_decode() {
        let (w, h) = (5, 3);
        let rgba: Vec<u8> = (0..w * h * 4).map(|i| (i * 7 % 256) as u8).collect();
        let png = encode(w, h, &rgba);
        assert_eq!(decode(&png).unwrap(), (w, h, rgba));
    }

    #[test]
    fn big_images_span_several_stored_blocks() {
        let (w, h) = (200, 150); // 120 KB > one 64 KB block
        let rgba: Vec<u8> = (0..w * h * 4).map(|i| (i % 251) as u8).collect();
        assert_eq!(decode(&encode(w, h, &rgba)).unwrap().2, rgba);
    }

    #[test]
    fn rejects_junk() {
        assert!(decode(b"hello").is_err());
        let mut png = encode(2, 2, &[0; 16]);
        png.truncate(png.len() - 30);
        assert!(decode(&png).is_err());
    }
}
