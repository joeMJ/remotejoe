//! Dekodierer für RFB-Rechtecke und Kodierung der erweiterten Zwischenablage.
//!
//! Der Bildpuffer ist durchgehend 32 Bit mit 8 Bit je Kanal (im Speicher B, G, R, X). Vom Server kann ein
//! kleineres Bildpunktformat angefordert werden (16 oder 8 Bit, siehe [`PixelFormat`]); die Dekodierer rechnen
//! eingehende Bildpunkte auf den Bildpuffer um.

use std::io::{self, Read, Write};

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::{Compression, Decompress, FlushDecompress, Status};

/// Bildpunktformat, das der Client beim Server anfordert (SetPixelFormat): immer little endian und echte Farben.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelFormat {
    /// Bits je Bildpunkt (8, 16, 32).
    pub bits: u8,
    /// Genutzte Bits (Farbtiefe).
    pub depth: u8,
    /// Höchstwerte Rot, Grün, Blau.
    pub max: [u16; 3],
    /// Bitverschiebung Rot, Grün, Blau.
    pub shift: [u8; 3],
}

impl PixelFormat {
    /// Volle Farbtiefe: 32 Bit, Tiefe 24 (B, G, R, X im Speicher; das bisherige feste Format).
    pub const FULL: PixelFormat = PixelFormat { bits: 32, depth: 24, max: [255, 255, 255], shift: [16, 8, 0] };
    /// Mittlere Farbtiefe: 16 Bit (5 Bit Rot, 6 Bit Grün, 5 Bit Blau).
    pub const MEDIUM: PixelFormat = PixelFormat { bits: 16, depth: 16, max: [31, 63, 31], shift: [11, 5, 0] };
    /// Niedrige Farbtiefe: 8 Bit (3 Bit Rot, 3 Bit Grün, 2 Bit Blau).
    pub const LOW: PixelFormat = PixelFormat { bits: 8, depth: 8, max: [7, 7, 3], shift: [0, 3, 6] };

    pub fn for_depth(d: rj_core::VncColorDepth) -> PixelFormat {
        match d {
            rj_core::VncColorDepth::Full => PixelFormat::FULL,
            rj_core::VncColorDepth::Medium => PixelFormat::MEDIUM,
            rj_core::VncColorDepth::Low => PixelFormat::LOW,
        }
    }

    /// Bytes je Bildpunkt in Raw und Hextile.
    pub fn bytes(&self) -> usize {
        usize::from(self.bits) / 8
    }

    /// Bytes je verkürztem Bildpunkt (CPIXEL bei ZRLE, TPIXEL bei Tight): 3 bei 32 Bit mit Tiefe 24, sonst wie Raw.
    pub fn compact_bytes(&self) -> usize {
        if self.bits == 32 && self.depth <= 24 {
            3
        } else {
            self.bytes()
        }
    }

    /// Wert eines Bildpunkts aus seinen Bytes (little endian).
    fn value(bytes: &[u8]) -> u32 {
        bytes.iter().rev().fold(0u32, |v, b| (v << 8) | u32::from(*b))
    }

    /// Farbanteile Rot, Grün, Blau eines Bildpunkts, jeweils in der Auflösung des Formats.
    pub fn components(&self, bytes: &[u8]) -> [u16; 3] {
        let v = Self::value(bytes);
        [0, 1, 2].map(|i| ((v >> self.shift[i]) & u32::from(self.max[i])) as u16)
    }

    /// Farbanteile Rot, Grün, Blau als B, G, R mit 8 Bit je Kanal.
    pub fn bgr_of(&self, c: [u16; 3]) -> [u8; 3] {
        let e = |i: usize| expand(c[i], self.max[i]);
        [e(2), e(1), e(0)]
    }

    /// Bildpunkt aus seinen Bytes (Raw, Hextile, ZRLE-CPIXEL) als B, G, R.
    pub fn bgr(&self, bytes: &[u8]) -> [u8; 3] {
        self.bgr_of(self.components(bytes))
    }

    /// Nachricht SetPixelFormat (Typ 0, 20 Bytes).
    pub fn set_message(&self) -> [u8; 20] {
        let mut m = [0u8; 20];
        m[4] = self.bits;
        m[5] = self.depth;
        m[6] = 0; // little endian
        m[7] = 1; // echte Farben
        for i in 0..3 {
            m[8 + 2 * i..10 + 2 * i].copy_from_slice(&self.max[i].to_be_bytes());
            m[14 + i] = self.shift[i];
        }
        m
    }

    /// Kurzbezeichnung für Protokoll und Meldungen.
    pub fn label(&self) -> String {
        format!("{} Bit", self.depth)
    }
}

/// Farbanteil auf 8 Bit strecken (gerundet).
fn expand(v: u16, max: u16) -> u8 {
    if max == 255 {
        v as u8
    } else {
        ((u32::from(v) * 255 + u32::from(max) / 2) / u32::from(max)) as u8
    }
}

/// Bildpuffer (BGRA, Alpha stets 255).
#[derive(Debug, Clone, Default)]
pub struct Framebuffer {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl Framebuffer {
    pub fn new(width: u32, height: u32) -> Self {
        Framebuffer { width, height, data: vec![0; width as usize * height as usize * 4] }
    }

    fn check(&self, x: u32, y: u32, w: u32, h: u32) -> io::Result<()> {
        if x as u64 + w as u64 > self.width as u64 || y as u64 + h as u64 > self.height as u64 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("Rechteck {x},{y} {w}×{h} außerhalb des Bildes")));
        }
        Ok(())
    }

    /// Setzt einen Bildpunkt aus B, G, R.
    #[inline]
    fn put(&mut self, x: u32, y: u32, px: [u8; 3]) {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        self.data[i] = px[0];
        self.data[i + 1] = px[1];
        self.data[i + 2] = px[2];
        self.data[i + 3] = 255;
    }

    pub fn fill(&mut self, x: u32, y: u32, w: u32, h: u32, px: [u8; 3]) -> io::Result<()> {
        self.check(x, y, w, h)?;
        for yy in y..y + h {
            for xx in x..x + w {
                self.put(xx, yy, px);
            }
        }
        Ok(())
    }

    /// Rohe Bildpunkte im Format `pf` übernehmen (bei [`PixelFormat::FULL`] B, G, R, X).
    pub fn raw(&mut self, x: u32, y: u32, w: u32, h: u32, src: &[u8], pf: &PixelFormat) -> io::Result<()> {
        self.check(x, y, w, h)?;
        let n = pf.bytes();
        if src.len() < w as usize * h as usize * n {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Rohdaten zu kurz"));
        }
        for row in 0..h as usize {
            for col in 0..w as usize {
                let s = (row * w as usize + col) * n;
                let px = if *pf == PixelFormat::FULL { [src[s], src[s + 1], src[s + 2]] } else { pf.bgr(&src[s..s + n]) };
                self.put(x + col as u32, y + row as u32, px);
            }
        }
        Ok(())
    }

    pub fn copy_rect(&mut self, x: u32, y: u32, w: u32, h: u32, sx: u32, sy: u32) -> io::Result<()> {
        self.check(x, y, w, h)?;
        self.check(sx, sy, w, h)?;
        let stride = self.width as usize * 4;
        let rows: Vec<usize> = if sy < y { (0..h as usize).rev().collect() } else { (0..h as usize).collect() };
        for r in rows {
            let s = (sy as usize + r) * stride + sx as usize * 4;
            let d = (y as usize + r) * stride + x as usize * 4;
            self.data.copy_within(s..s + w as usize * 4, d);
        }
        Ok(())
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        *self = Framebuffer::new(width, height);
    }
}

/// Ein Bildpunkt im Format `pf` aus dem Strom, als B, G, R.
fn read_px(r: &mut impl Read, pf: &PixelFormat) -> io::Result<[u8; 3]> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b[..pf.bytes()])?;
    Ok(pf.bgr(&b[..pf.bytes()]))
}

/// Hextile (Kodierung 5).
pub fn hextile(fb: &mut Framebuffer, r: &mut impl Read, pf: &PixelFormat, x: u32, y: u32, w: u32, h: u32) -> io::Result<()> {
    fb.check(x, y, w, h)?;
    let (mut bg, mut fg) = ([0u8; 3], [0u8; 3]);
    let mut ty = y;
    while ty < y + h {
        let th = 16.min(y + h - ty);
        let mut tx = x;
        while tx < x + w {
            let tw = 16.min(x + w - tx);
            let mut sub = [0u8; 1];
            r.read_exact(&mut sub)?;
            let sub = sub[0];
            if sub & 1 != 0 {
                let mut buf = vec![0u8; tw as usize * th as usize * pf.bytes()];
                r.read_exact(&mut buf)?;
                fb.raw(tx, ty, tw, th, &buf, pf)?;
            } else {
                if sub & 2 != 0 {
                    bg = read_px(r, pf)?;
                }
                fb.fill(tx, ty, tw, th, bg)?;
                if sub & 4 != 0 {
                    fg = read_px(r, pf)?;
                }
                if sub & 8 != 0 {
                    let mut n = [0u8; 1];
                    r.read_exact(&mut n)?;
                    for _ in 0..n[0] {
                        let color = if sub & 16 != 0 { read_px(r, pf)? } else { fg };
                        let mut xy = [0u8; 2];
                        r.read_exact(&mut xy)?;
                        let (sx, sy) = ((xy[0] >> 4) as u32, (xy[0] & 15) as u32);
                        let (sw, sh) = ((xy[1] >> 4) as u32 + 1, (xy[1] & 15) as u32 + 1);
                        if sx + sw > tw || sy + sh > th {
                            return Err(io::Error::new(io::ErrorKind::InvalidData, "Hextile-Teilrechteck außerhalb der Kachel"));
                        }
                        fb.fill(tx + sx, ty + sy, sw, sh, color)?;
                    }
                }
            }
            tx += 16;
        }
        ty += 16;
    }
    Ok(())
}

/// Zustand des ZRLE-Datenstroms (ein zlib-Strom je Verbindung).
pub struct Zrle {
    inflate: Decompress,
}

impl Default for Zrle {
    fn default() -> Self {
        Zrle { inflate: Decompress::new(true) }
    }
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
    pf: PixelFormat,
}

impl Cursor<'_> {
    fn u8(&mut self) -> io::Result<u8> {
        let b = *self.data.get(self.pos).ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "ZRLE-Daten zu kurz"))?;
        self.pos += 1;
        Ok(b)
    }

    /// CPIXEL: 3 Bytes bei 32 Bit mit Tiefe 24 (die niederwertigen Bytes, little endian), sonst die Bytes des Bildpunkts.
    fn cpixel(&mut self) -> io::Result<[u8; 3]> {
        let n = self.pf.compact_bytes();
        let end = self.pos + n;
        let b = self.data.get(self.pos..end).ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "ZRLE-Daten zu kurz"))?;
        let px = self.pf.bgr(b);
        self.pos = end;
        Ok(px)
    }
}

impl Zrle {
    /// ZRLE (Kodierung 16). `data` ist der komprimierte Block des Rechtecks.
    pub fn decode(&mut self, fb: &mut Framebuffer, data: &[u8], pf: &PixelFormat, x: u32, y: u32, w: u32, h: u32) -> io::Result<()> {
        fb.check(x, y, w, h)?;
        let mut out = Vec::with_capacity(w as usize * h as usize * 3 + 1024);
        let mut input = data;
        loop {
            if out.capacity() - out.len() < 4096 {
                out.reserve(64 * 1024);
            }
            let before_in = self.inflate.total_in();
            let st = self
                .inflate
                .decompress_vec(input, &mut out, FlushDecompress::Sync)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("ZRLE: {e}")))?;
            let used = (self.inflate.total_in() - before_in) as usize;
            input = &input[used..];
            if input.is_empty() && out.len() < out.capacity() {
                break;
            }
            if matches!(st, Status::StreamEnd) || (used == 0 && input.is_empty()) {
                break;
            }
        }
        let mut c = Cursor { data: &out, pos: 0, pf: *pf };
        let mut ty = y;
        while ty < y + h {
            let th = 64.min(y + h - ty);
            let mut tx = x;
            while tx < x + w {
                let tw = 64.min(x + w - tx);
                Self::tile(fb, &mut c, tx, ty, tw, th)?;
                tx += 64;
            }
            ty += 64;
        }
        Ok(())
    }

    fn tile(fb: &mut Framebuffer, c: &mut Cursor, tx: u32, ty: u32, tw: u32, th: u32) -> io::Result<()> {
        let sub = c.u8()?;
        let n = (tw * th) as usize;
        match sub {
            0 => {
                for i in 0..n {
                    let px = c.cpixel()?;
                    fb.put(tx + (i as u32 % tw), ty + (i as u32 / tw), px);
                }
            }
            1 => {
                let px = c.cpixel()?;
                fb.fill(tx, ty, tw, th, px)?;
            }
            2..=16 => {
                let size = sub as usize;
                let palette: Vec<[u8; 3]> = (0..size).map(|_| c.cpixel()).collect::<io::Result<_>>()?;
                let bits = match size {
                    2 => 1,
                    3..=4 => 2,
                    _ => 4,
                };
                for row in 0..th {
                    let mut byte = 0u8;
                    let mut left = 0;
                    for col in 0..tw {
                        if left == 0 {
                            byte = c.u8()?;
                            left = 8;
                        }
                        left -= bits;
                        let idx = ((byte >> left) & ((1 << bits) - 1)) as usize;
                        let px = *palette.get(idx).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "ZRLE-Palettenindex"))?;
                        fb.put(tx + col, ty + row, px);
                    }
                }
            }
            128 => {
                let mut i = 0;
                while i < n {
                    let px = c.cpixel()?;
                    let len = Self::run_len(c)?;
                    for _ in 0..len.min(n - i) {
                        fb.put(tx + (i as u32 % tw), ty + (i as u32 / tw), px);
                        i += 1;
                    }
                }
            }
            130..=255 => {
                let size = (sub - 128) as usize;
                let palette: Vec<[u8; 3]> = (0..size).map(|_| c.cpixel()).collect::<io::Result<_>>()?;
                let mut i = 0;
                while i < n {
                    let b = c.u8()?;
                    let idx = (b & 127) as usize;
                    let px = *palette.get(idx).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "ZRLE-Palettenindex"))?;
                    let len = if b & 128 != 0 { Self::run_len(c)? } else { 1 };
                    for _ in 0..len.min(n - i) {
                        fb.put(tx + (i as u32 % tw), ty + (i as u32 / tw), px);
                        i += 1;
                    }
                }
            }
            _ => return Err(io::Error::new(io::ErrorKind::InvalidData, format!("ZRLE-Unterkodierung {sub} unbekannt"))),
        }
        Ok(())
    }

    fn run_len(c: &mut Cursor) -> io::Result<usize> {
        let mut len = 1usize;
        loop {
            let b = c.u8()?;
            len += b as usize;
            if b != 255 {
                return Ok(len);
            }
        }
    }
}

/// Was ein Tight-Rechteck enthielt (für das Sitzungsprotokoll).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TightKind {
    Fill,
    Jpeg,
    Basic,
}

/// Zustand der Tight-Kodierung: vier zlib-Ströme je Verbindung.
pub struct Tight {
    streams: [Decompress; 4],
}

impl Default for Tight {
    fn default() -> Self {
        Tight { streams: std::array::from_fn(|_| Decompress::new(true)) }
    }
}

fn read1(r: &mut impl Read) -> io::Result<u8> {
    let mut b = [0u8; 1];
    r.read_exact(&mut b)?;
    Ok(b[0])
}

fn read_exact_vec(r: &mut impl Read, n: usize) -> io::Result<Vec<u8>> {
    let mut v = vec![0u8; n];
    r.read_exact(&mut v)?;
    Ok(v)
}

/// Längenangabe von Tight: 1–3 Bytes, je 7 Bit, höchstes Bit heißt „weiter“.
fn compact_len(r: &mut impl Read) -> io::Result<usize> {
    let b0 = read1(r)?;
    let mut len = usize::from(b0 & 0x7f);
    if b0 & 0x80 != 0 {
        let b1 = read1(r)?;
        len |= usize::from(b1 & 0x7f) << 7;
        if b1 & 0x80 != 0 {
            len |= usize::from(read1(r)?) << 14;
        }
    }
    Ok(len)
}

/// Farbanteile eines TPIXEL: bei 3 Bytes (32 Bit, Tiefe 24) R, G, B je 8 Bit, sonst wie das Bildpunktformat.
fn tcomponents(pf: &PixelFormat, b: &[u8]) -> [u16; 3] {
    if pf.compact_bytes() == 3 {
        [u16::from(b[0]), u16::from(b[1]), u16::from(b[2])]
    } else {
        pf.components(b)
    }
}

fn tpixel(pf: &PixelFormat, b: &[u8]) -> [u8; 3] {
    pf.bgr_of(tcomponents(pf, b))
}

/// zlib-Teilstrom fortsetzen, bis `total` Bytes vorliegen.
fn inflate(z: &mut Decompress, mut input: &[u8], total: usize) -> io::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(total);
    while out.len() < total {
        let before_in = z.total_in();
        let before_out = out.len();
        let st = z.decompress_vec(input, &mut out, FlushDecompress::Sync).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("Tight zlib: {e}")))?;
        input = &input[(z.total_in() - before_in) as usize..];
        if out.len() == before_out && (input.is_empty() || matches!(st, Status::StreamEnd | Status::BufError)) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("Tight zlib: {} von {total} Bytes", out.len())));
        }
    }
    out.truncate(total);
    Ok(out)
}

impl Tight {
    /// Tight (Kodierung 7): Füllung, JPEG oder Grunddaten (roh, Palette, Verlauf), wahlweise zlib-komprimiert.
    pub fn decode(&mut self, fb: &mut Framebuffer, r: &mut impl Read, pf: &PixelFormat, x: u32, y: u32, w: u32, h: u32) -> io::Result<TightKind> {
        fb.check(x, y, w, h)?;
        let ctl = read1(r)?;
        for (i, z) in self.streams.iter_mut().enumerate() {
            if ctl & (1 << i) != 0 {
                *z = Decompress::new(true);
            }
        }
        let tb = pf.compact_bytes();
        let (wu, hu) = (w as usize, h as usize);
        match ctl >> 4 {
            0x08 => {
                let px = read_exact_vec(r, tb)?;
                fb.fill(x, y, w, h, tpixel(pf, &px))?;
                Ok(TightKind::Fill)
            }
            0x09 => {
                let len = compact_len(r)?;
                let data = read_exact_vec(r, len)?;
                let rgb = decode_jpeg(&data, w, h)?;
                for i in 0..wu * hu {
                    fb.put(x + (i % wu) as u32, y + (i / wu) as u32, [rgb[3 * i + 2], rgb[3 * i + 1], rgb[3 * i]]);
                }
                Ok(TightKind::Jpeg)
            }
            k if k <= 0x07 => {
                let stream = usize::from(k & 3);
                let filter = if k & 4 != 0 { read1(r)? } else { 0 };
                let mut palette: Vec<[u16; 3]> = Vec::new();
                let total = match filter {
                    0 | 2 => wu * hu * tb,
                    1 => {
                        let n = usize::from(read1(r)?) + 1;
                        for _ in 0..n {
                            let b = read_exact_vec(r, tb)?;
                            palette.push(tcomponents(pf, &b));
                        }
                        if n == 2 { wu.div_ceil(8) * hu } else { wu * hu }
                    }
                    f => return Err(io::Error::new(io::ErrorKind::InvalidData, format!("Tight-Filter {f} unbekannt"))),
                };
                let data = if total < 12 {
                    read_exact_vec(r, total)?
                } else {
                    let len = compact_len(r)?;
                    let z = read_exact_vec(r, len)?;
                    inflate(&mut self.streams[stream], &z, total)?
                };
                match filter {
                    0 => {
                        for i in 0..wu * hu {
                            fb.put(x + (i % wu) as u32, y + (i / wu) as u32, tpixel(pf, &data[i * tb..i * tb + tb]));
                        }
                    }
                    1 => {
                        let color = |idx: usize| palette.get(idx).copied().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Tight-Palettenindex"));
                        if palette.len() == 2 {
                            let row = wu.div_ceil(8);
                            for yy in 0..hu {
                                for xx in 0..wu {
                                    let bit = (data[yy * row + xx / 8] >> (7 - xx % 8)) & 1;
                                    fb.put(x + xx as u32, y + yy as u32, pf.bgr_of(color(usize::from(bit))?));
                                }
                            }
                        } else {
                            for i in 0..wu * hu {
                                fb.put(x + (i % wu) as u32, y + (i / wu) as u32, pf.bgr_of(color(usize::from(data[i]))?));
                            }
                        }
                    }
                    _ => {
                        // Verlauf: jeder Farbanteil wird aus linkem, oberem und links-oberem Nachbarn vorhergesagt.
                        let max = if tb == 3 { [255u16; 3] } else { pf.max };
                        let mut prev = vec![[0u16; 3]; wu];
                        let mut cur = vec![[0u16; 3]; wu];
                        for yy in 0..hu {
                            let mut left = [0u16; 3];
                            for xx in 0..wu {
                                let d = tcomponents(pf, &data[(yy * wu + xx) * tb..(yy * wu + xx) * tb + tb]);
                                for c in 0..3 {
                                    let pred = if yy == 0 {
                                        left[c]
                                    } else if xx == 0 {
                                        prev[xx][c]
                                    } else {
                                        (i32::from(left[c]) + i32::from(prev[xx][c]) - i32::from(prev[xx - 1][c])).clamp(0, i32::from(max[c])) as u16
                                    };
                                    cur[xx][c] = (pred + d[c]) & max[c];
                                }
                                left = cur[xx];
                                fb.put(x + xx as u32, y + yy as u32, pf.bgr_of(cur[xx]));
                            }
                            std::mem::swap(&mut prev, &mut cur);
                        }
                    }
                }
                Ok(TightKind::Basic)
            }
            0x0A => Err(io::Error::new(io::ErrorKind::InvalidData, "Tight PNG nicht angefordert")),
            other => Err(io::Error::new(io::ErrorKind::InvalidData, format!("Tight-Steuerbyte {other:#x} unbekannt"))),
        }
    }
}

/// JPEG-Daten (Tight) in R, G, B je 8 Bit, genau `w`×`h`.
fn decode_jpeg(data: &[u8], w: u32, h: u32) -> io::Result<Vec<u8>> {
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;
    let opts = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB).set_max_width(w as usize).set_max_height(h as usize);
    let mut d = zune_jpeg::JpegDecoder::new_with_options(data, opts);
    let rgb = d.decode().map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("Tight JPEG: {e}")))?;
    let info = d.info().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Tight JPEG: keine Bildangaben"))?;
    if u32::from(info.width) != w || u32::from(info.height) != h || rgb.len() != w as usize * h as usize * 3 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("Tight JPEG: {}×{} statt {w}×{h}", info.width, info.height)));
    }
    Ok(rgb)
}

/// Erweiterte Zwischenablage (Pseudo-Kodierung 0xC0A1E5CE).
pub mod extclip {
    use super::*;

    pub const PSEUDO_ENCODING: i32 = 0xC0A1E5CEu32 as i32;
    pub const FORMAT_TEXT: u32 = 1 << 0;
    pub const CAPS: u32 = 1 << 24;
    pub const REQUEST: u32 = 1 << 25;
    pub const PEEK: u32 = 1 << 26;
    pub const NOTIFY: u32 = 1 << 27;
    pub const PROVIDE: u32 = 1 << 28;

    /// Eigene Fähigkeiten: Text, alle Aktionen, Größenlimit.
    pub fn caps(limit: u32) -> Vec<u8> {
        let mut out = (CAPS | FORMAT_TEXT | REQUEST | PEEK | NOTIFY | PROVIDE).to_be_bytes().to_vec();
        out.extend_from_slice(&limit.to_be_bytes());
        out
    }

    pub fn simple(action: u32) -> Vec<u8> {
        (action | FORMAT_TEXT).to_be_bytes().to_vec()
    }

    /// `provide` mit Text: UTF-8, CRLF, Null am Ende, zlib-komprimiert.
    pub fn provide_text(text: &str) -> io::Result<Vec<u8>> {
        let crlf = text.replace("\r\n", "\n").replace('\n', "\r\n");
        let mut payload = crlf.into_bytes();
        payload.push(0);
        let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
        z.write_all(&(payload.len() as u32).to_be_bytes())?;
        z.write_all(&payload)?;
        let mut out = (PROVIDE | FORMAT_TEXT).to_be_bytes().to_vec();
        out.extend_from_slice(&z.finish()?);
        Ok(out)
    }

    /// Liest den Text aus einer `provide`-Nachricht (ohne Kennzeichen).
    /// Text muss gültiges UTF-8 sein; CRLF wird zu LF.
    pub fn parse_provide_text(flags: u32, data: &[u8], limit: usize) -> io::Result<Option<String>> {
        if flags & FORMAT_TEXT == 0 {
            return Ok(None);
        }
        let mut z = ZlibDecoder::new(data);
        let mut len = [0u8; 4];
        z.read_exact(&mut len)?;
        let len = u32::from_be_bytes(len) as usize;
        if len > limit {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("Zwischenablage zu groß ({len} Bytes)")));
        }
        let mut buf = vec![0u8; len];
        z.read_exact(&mut buf)?;
        while buf.last() == Some(&0) {
            buf.pop();
        }
        let text = rj_core::charset::validate_utf8(&buf, "Zwischenablage der Gegenstelle")
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        Ok(Some(text.replace("\r\n", "\n")))
    }
}

/// Text für die einfache Zwischenablage (Latin-1). `Err` mit den Zeichen,
/// die nicht darstellbar sind.
pub fn to_latin1(text: &str) -> Result<Vec<u8>, String> {
    let bad: String = text.chars().filter(|c| *c as u32 > 0xFF).take(10).collect();
    if !bad.is_empty() {
        return Err(bad);
    }
    Ok(text.replace("\r\n", "\n").chars().map(|c| c as u32 as u8).collect())
}

pub fn from_latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect::<String>().replace("\r\n", "\n")
}

/// Braucht das Zeichen auf einer US-Tastatur die Umschalttaste (Großbuchstaben und obere Zeichen der Tasten)?
pub fn needs_shift(c: char) -> bool {
    c.is_ascii_uppercase() || "~!@#$%^&*()_+{}|:\"<>?".contains(c)
}

/// Keysym für ein Unicode-Zeichen.
pub fn keysym_for(c: char) -> u32 {
    match c {
        '\n' | '\r' => 0xff0d,
        '\t' => 0xff09,
        '\u{8}' => 0xff08,
        c if (c as u32) < 0x100 => c as u32,
        c => 0x0100_0000 | c as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const F: PixelFormat = PixelFormat::FULL;

    fn px(fb: &Framebuffer, x: usize, y: usize) -> [u8; 3] {
        let i = (y * fb.width as usize + x) * 4;
        [fb.data[i], fb.data[i + 1], fb.data[i + 2]]
    }

    #[test]
    fn raw_and_copyrect() {
        let mut fb = Framebuffer::new(4, 4);
        let red = [0u8, 0, 255, 0].repeat(4);
        fb.raw(0, 0, 2, 2, &red, &F).unwrap();
        fb.copy_rect(2, 2, 2, 2, 0, 0).unwrap();
        assert_eq!(&fb.data[(2 * 4 + 2) * 4..(2 * 4 + 2) * 4 + 4], &[0, 0, 255, 255]);
        assert!(fb.raw(3, 3, 2, 2, &red, &F).is_err(), "außerhalb wird abgelehnt");
        // Überlappendes Kopieren nach unten.
        let mut fb = Framebuffer::new(1, 3);
        fb.raw(0, 0, 1, 1, &[1, 2, 3, 0], &F).unwrap();
        fb.copy_rect(0, 1, 1, 2, 0, 0).unwrap();
        assert_eq!(&fb.data[4..8], &[1, 2, 3, 255]);
    }

    /// 16 und 8 Bit: Anteile werden auf 8 Bit gestreckt; Weiß bleibt Weiß, Schwarz bleibt Schwarz.
    #[test]
    fn smaller_pixel_formats_expand_to_full_range() {
        let m = PixelFormat::MEDIUM;
        assert_eq!(m.bgr(&[0xff, 0xff]), [255, 255, 255]);
        assert_eq!(m.bgr(&[0x00, 0xf8]), [0, 0, 255], "nur Rot (Bits 11–15)");
        assert_eq!(m.bgr(&[0x1f, 0x00]), [255, 0, 0], "nur Blau (Bits 0–4)");
        assert_eq!(m.bgr(&[0xe0, 0x07]), [0, 255, 0], "nur Grün (Bits 5–10)");
        let l = PixelFormat::LOW;
        assert_eq!(l.bgr(&[0xff]), [255, 255, 255]);
        assert_eq!(l.bgr(&[0x07]), [0, 0, 255]);
        assert_eq!(l.bgr(&[0xc0]), [255, 0, 0]);
        assert_eq!(l.bgr(&[0x24]), [0, 146, 146], "Rot und Grün je 4 von 7, kein Blau");
        assert_eq!((F.bytes(), F.compact_bytes(), m.bytes(), m.compact_bytes(), l.bytes(), l.compact_bytes()), (4, 3, 2, 2, 1, 1));
        let msg = F.set_message();
        assert_eq!(&msg[..], &[0u8, 0, 0, 0, 32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0], "wie das bisherige feste Format");
        assert_eq!(&m.set_message()[4..17], &[16, 16, 0, 1, 0, 31, 0, 63, 0, 31, 11, 5, 0]);
        // Raw in 16 Bit: zwei Bildpunkte Weiß, Rot.
        let mut fb = Framebuffer::new(2, 1);
        fb.raw(0, 0, 2, 1, &[0xff, 0xff, 0x00, 0xf8], &m).unwrap();
        assert_eq!((px(&fb, 0, 0), px(&fb, 1, 0)), ([255, 255, 255], [0, 0, 255]));
        assert_eq!(PixelFormat::for_depth(rj_core::VncColorDepth::Low), l);
    }

    #[test]
    fn hextile_tiles() {
        let mut fb = Framebuffer::new(20, 16);
        let mut data = Vec::new();
        // Kachel 1 (16×16): Hintergrund blau, ein grünes Teilrechteck 2×2 bei 1,1 (Vordergrund).
        data.extend_from_slice(&[2 | 4 | 8, 255, 0, 0, 0, 0, 255, 0, 0, 1, 0x11, 0x11]);
        // Kachel 2 (4×16): roh.
        data.push(1);
        data.extend_from_slice(&[9, 9, 9, 0].repeat(4 * 16));
        hextile(&mut fb, &mut &data[..], &F, 0, 0, 20, 16).unwrap();
        assert_eq!(px(&fb, 0, 0), [255, 0, 0]);
        assert_eq!(px(&fb, 1, 1), [0, 255, 0]);
        assert_eq!(px(&fb, 2, 2), [0, 255, 0]);
        assert_eq!(px(&fb, 3, 3), [255, 0, 0]);
        assert_eq!(px(&fb, 19, 15), [9, 9, 9]);
        // Dieselbe Kachelstruktur in 8 Bit: Hintergrund Blau (0xc0), Vordergrund Grün (0x38), roh 0xff.
        let mut fb = Framebuffer::new(20, 16);
        let mut data = vec![2 | 4 | 8, 0xc0, 0x38, 1, 0x11, 0x11, 1];
        data.extend_from_slice(&[0xffu8; 4 * 16]);
        hextile(&mut fb, &mut &data[..], &PixelFormat::LOW, 0, 0, 20, 16).unwrap();
        assert_eq!((px(&fb, 0, 0), px(&fb, 1, 1), px(&fb, 19, 15)), ([255, 0, 0], [0, 255, 0], [255, 255, 255]));
    }

    fn zlib(data: &[u8], enc: &mut flate2::Compress) -> Vec<u8> {
        let mut out = Vec::with_capacity(data.len() + 128);
        enc.compress_vec(data, &mut out, flate2::FlushCompress::Sync).unwrap();
        out
    }

    #[test]
    fn zrle_subencodings_with_persistent_stream() {
        let mut enc = flate2::Compress::new(Compression::default(), true);
        let mut z = Zrle::default();
        let mut fb = Framebuffer::new(70, 2);
        // Rechteck 1: 70×2 → zwei Kacheln: einfarbig, dann einfaches RLE.
        let mut raw = vec![1, 10, 20, 30];
        raw.extend_from_slice(&[128, 1, 2, 3, 5, 4, 5, 6, 5]); // Kachel 6×2: Läufe 6 + 6
        let c = zlib(&raw, &mut enc);
        z.decode(&mut fb, &c, &F, 0, 0, 70, 2).unwrap();
        assert_eq!(px(&fb, 63, 1), [10, 20, 30]);
        assert_eq!(px(&fb, 64, 0), [1, 2, 3]);
        assert_eq!(px(&fb, 69, 0), [1, 2, 3]);
        assert_eq!(px(&fb, 66, 1), [4, 5, 6]);
        // Rechteck 2 im selben Strom: gepackte Palette (2 Farben, 1 Bit) 4×2.
        let raw = vec![2, 0, 0, 0, 9, 9, 9, 0b1010_0000, 0b0101_0000];
        let c = zlib(&raw, &mut enc);
        z.decode(&mut fb, &c, &F, 0, 0, 4, 2).unwrap();
        assert_eq!(px(&fb, 0, 0), [9, 9, 9]);
        assert_eq!(px(&fb, 1, 0), [0, 0, 0]);
        assert_eq!(px(&fb, 1, 1), [9, 9, 9]);
        // Paletten-RLE: 2 Farben, Lauf von 7 mit Index 1, dann einmal Index 0.
        let raw = vec![130, 1, 1, 1, 2, 2, 2, 0x81, 6, 0x00];
        let c = zlib(&raw, &mut enc);
        z.decode(&mut fb, &c, &F, 0, 0, 4, 2).unwrap();
        assert_eq!(px(&fb, 2, 1), [2, 2, 2]);
        assert_eq!(px(&fb, 3, 1), [1, 1, 1]);
        // 16 Bit: CPIXEL hat 2 Bytes; einfarbige Kachel Rot.
        let mut enc16 = flate2::Compress::new(Compression::default(), true);
        let mut z16 = Zrle::default();
        let mut fb16 = Framebuffer::new(3, 1);
        let c = zlib(&[1, 0x00, 0xf8], &mut enc16);
        z16.decode(&mut fb16, &c, &PixelFormat::MEDIUM, 0, 0, 3, 1).unwrap();
        assert_eq!(px(&fb16, 2, 0), [0, 0, 255]);
    }

    /// Tight: Füllung, rohe Bildpunkte (kurz, unkomprimiert), Palette mit 1 Bit und 8 Bit, zlib-Strom über zwei
    /// Rechtecke hinweg, Zurücksetzen eines Stroms, Verlaufsfilter.
    #[test]
    fn tight_fill_copy_palette_zlib_gradient() {
        let mut t = Tight::default();
        let mut fb = Framebuffer::new(8, 4);
        // Füllung (0x80): TPIXEL R, G, B.
        t.decode(&mut fb, &mut &[0x80u8, 10, 20, 30][..], &F, 0, 0, 8, 4).unwrap();
        assert_eq!(px(&fb, 7, 3), [30, 20, 10]);
        // Roh ohne Filter, 2×1 → 6 Bytes (< 12: unkomprimiert), Strom 1 (Bits 4–5).
        t.decode(&mut fb, &mut &[0x10u8, 1, 2, 3, 4, 5, 6][..], &F, 0, 0, 2, 1).unwrap();
        assert_eq!((px(&fb, 0, 0), px(&fb, 1, 0)), ([3, 2, 1], [6, 5, 4]));
        // Palette, 2 Farben, 1 Bit je Bildpunkt, 8×1 = 1 Byte je Zeile.
        let msg = [0x40u8, 1, 1, 255, 255, 255, 0, 0, 0, 0b1010_0101];
        t.decode(&mut fb, &mut &msg[..], &F, 0, 1, 8, 1).unwrap();
        assert_eq!((px(&fb, 0, 1), px(&fb, 1, 1), px(&fb, 7, 1)), ([0, 0, 0], [255, 255, 255], [0, 0, 0]));
        // Palette, 3 Farben, 1 Byte je Bildpunkt, 4×1.
        let msg = [0x40u8, 1, 2, 9, 9, 9, 8, 8, 8, 7, 7, 7, 2, 1, 0, 2];
        t.decode(&mut fb, &mut &msg[..], &F, 0, 2, 4, 1).unwrap();
        assert_eq!((px(&fb, 0, 2), px(&fb, 1, 2), px(&fb, 2, 2)), ([7, 7, 7], [8, 8, 8], [9, 9, 9]));
        // zlib (Strom 2): 4×4 Bildpunkte roh = 48 Bytes, verteilt auf zwei Rechtecke im selben Strom.
        let mut st2 = flate2::Compress::new(Compression::default(), true);
        let raw: Vec<u8> = (0..48u8).collect();
        let (a, b) = raw.split_at(24);
        for (i, part) in [a, b].into_iter().enumerate() {
            let z = zlib(part, &mut st2);
            let mut msg = vec![0x20u8, z.len() as u8];
            msg.extend_from_slice(&z);
            t.decode(&mut fb, &mut &msg[..], &F, 0, i as u32 * 2, 4, 2).unwrap();
        }
        assert_eq!((px(&fb, 0, 0), px(&fb, 3, 3)), ([2, 1, 0], [47, 46, 45]));
        // Strom 2 zurücksetzen (Bit 2) und mit einem frischen Packer weitermachen.
        let mut st2b = flate2::Compress::new(Compression::default(), true);
        let z = zlib(&[9u8; 12], &mut st2b);
        let mut msg = vec![0x24u8, z.len() as u8];
        msg.extend_from_slice(&z);
        t.decode(&mut fb, &mut &msg[..], &F, 0, 0, 4, 1).unwrap();
        assert_eq!(px(&fb, 3, 0), [9, 9, 9]);
        // Verlauf (Filter 2), 2×2, Zielwerte: (10,20,30) (12,22,32) / (11,21,31) (13,23,33).
        // Zeile 0: Deltas zum linken Nachbarn; Zeile 1: erster = oberer, dann links+oben−linksoben.
        // 12 Bytes sind nicht mehr „kurz“ (< 12), also zlib-komprimiert über Strom 0.
        let mut st0 = flate2::Compress::new(Compression::default(), true);
        let z = zlib(&[10, 20, 30, 2, 2, 2, 1, 1, 1, 0, 0, 0], &mut st0);
        let mut msg = vec![0x40u8, 2, z.len() as u8];
        msg.extend_from_slice(&z);
        t.decode(&mut fb, &mut &msg[..], &F, 4, 0, 2, 2).unwrap();
        assert_eq!((px(&fb, 4, 0), px(&fb, 5, 0), px(&fb, 4, 1), px(&fb, 5, 1)), ([30, 20, 10], [32, 22, 12], [31, 21, 11], [33, 23, 13]));
        // Längenangabe über mehrere Bytes.
        assert_eq!(compact_len(&mut &[0x7fu8][..]).unwrap(), 127);
        assert_eq!(compact_len(&mut &[0x80u8, 0x01][..]).unwrap(), 128);
        assert_eq!(compact_len(&mut &[0x80u8, 0x80, 0x01][..]).unwrap(), 1 << 14);
        // 8 Bit: Füllung mit einem Byte.
        let mut fb8 = Framebuffer::new(2, 1);
        t.decode(&mut fb8, &mut &[0x80u8, 0x07][..], &PixelFormat::LOW, 0, 0, 2, 1).unwrap();
        assert_eq!(px(&fb8, 1, 0), [0, 0, 255]);
    }

    /// Tight mit JPEG: ein 8×8-Bild in einer Farbe (erzeugt mit ImageMagick, Qualität 95).
    #[test]
    fn tight_jpeg() {
        const ROT_JPG: &[u8] = &[
            0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0x4a, 0x46, 0x49, 0x46, 0x00, 0x01, 0x01, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0xff, 0xdb, 0x00, 0x43,
            0x00, 0x02, 0x01, 0x01, 0x01, 0x01, 0x01, 0x02, 0x01, 0x01, 0x01, 0x02, 0x02, 0x02, 0x02, 0x02, 0x04, 0x03, 0x02, 0x02, 0x02, 0x02, 0x05, 0x04,
            0x04, 0x03, 0x04, 0x06, 0x05, 0x06, 0x06, 0x06, 0x05, 0x06, 0x06, 0x06, 0x07, 0x09, 0x08, 0x06, 0x07, 0x09, 0x07, 0x06, 0x06, 0x08, 0x0b, 0x08,
            0x09, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x06, 0x08, 0x0b, 0x0c, 0x0b, 0x0a, 0x0c, 0x09, 0x0a, 0x0a, 0x0a, 0xff, 0xdb, 0x00, 0x43, 0x01, 0x02, 0x02,
            0x02, 0x02, 0x02, 0x02, 0x05, 0x03, 0x03, 0x05, 0x0a, 0x07, 0x06, 0x07, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a,
            0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a,
            0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0xff, 0xc0, 0x00, 0x11, 0x08, 0x00, 0x08, 0x00, 0x08, 0x03,
            0x01, 0x11, 0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01, 0xff, 0xc4, 0x00, 0x14, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x08, 0xff, 0xc4, 0x00, 0x14, 0x10, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xc4, 0x00, 0x15, 0x01, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x06, 0x09, 0xff, 0xc4, 0x00, 0x14, 0x11, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0xff, 0xda, 0x00, 0x0c, 0x03, 0x01, 0x00, 0x02, 0x11, 0x03, 0x11, 0x00, 0x3f, 0x00, 0x27, 0x83, 0xaa, 0x63, 0xff, 0xd9,
        ];
        let mut t = Tight::default();
        let mut fb = Framebuffer::new(8, 8);
        let mut msg = vec![0x90u8];
        msg.extend_from_slice(&[(ROT_JPG.len() & 0x7f) as u8 | 0x80, (ROT_JPG.len() >> 7) as u8]);
        msg.extend_from_slice(ROT_JPG);
        assert_eq!(t.decode(&mut fb, &mut &msg[..], &F, 0, 0, 8, 8).unwrap(), TightKind::Jpeg);
        let p = px(&fb, 3, 5);
        assert!((i32::from(p[2]) - 200).abs() <= 6 && (i32::from(p[1]) - 30).abs() <= 6 && (i32::from(p[0]) - 60).abs() <= 6, "Rot (200,30,60) erwartet, {p:?}");
        // Falsche Größe wird abgelehnt.
        assert!(t.decode(&mut Framebuffer::new(4, 4), &mut &msg[..], &F, 0, 0, 4, 4).is_err());
    }

    #[test]
    fn extended_clipboard_text() {
        let msg = extclip::provide_text("Grüße 🚀\nZeile2").unwrap();
        let flags = u32::from_be_bytes(msg[..4].try_into().unwrap());
        assert_eq!(flags, extclip::PROVIDE | extclip::FORMAT_TEXT);
        let t = extclip::parse_provide_text(flags, &msg[4..], 1 << 20).unwrap().unwrap();
        assert_eq!(t, "Grüße 🚀\nZeile2");
        assert!(extclip::parse_provide_text(flags, &msg[4..], 4).is_err(), "Größenlimit");
    }

    #[test]
    fn latin1_fallback_detects_loss() {
        assert_eq!(to_latin1("Grüße").unwrap(), b"Gr\xfc\xdfe");
        assert_eq!(to_latin1("a🚀€").unwrap_err(), "🚀€");
        assert_eq!(from_latin1(b"Gr\xfc\xdfe"), "Grüße");
    }

    #[test]
    fn shift_for_upper_and_shifted_symbols() {
        assert!(needs_shift('A') && needs_shift('Z') && needs_shift('@') && needs_shift('"') && needs_shift('?'));
        assert!(!needs_shift('a') && !needs_shift('1') && !needs_shift('-') && !needs_shift('ü') && !needs_shift('\n'));
    }

    #[test]
    fn keysyms() {
        assert_eq!(keysym_for('a'), 0x61);
        assert_eq!(keysym_for('ü'), 0xFC);
        assert_eq!(keysym_for('€'), 0x0100_20AC);
        assert_eq!(keysym_for('🚀'), 0x0101_F680);
    }
}
