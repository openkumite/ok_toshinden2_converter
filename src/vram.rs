//! TIM/PXL/CLT loading into an emulated 1024x512 VRAM, and texel lookup.
use crate::bytes::{at, word};
use anyhow::{Result, ensure};

#[derive(Clone)]
pub struct Vram(Vec<u16>);

impl Default for Vram {
    fn default() -> Vram {
        Vram(vec![0; 1024 * 512])
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct Tim {
    /// 0 = 4 bit, 1 = 8 bit, 2 = 15 bit
    pub depth: u32,
    pub clut: Option<Rect>,
    pub image: Option<Rect>,
}

pub fn rgba(c: u16) -> [u8; 4] {
    if c == 0 {
        return [0; 4];
    }
    let e = |v: u16| ((v & 31) << 3 | (v & 31) >> 2) as u8;
    [e(c), e(c >> 5), e(c >> 10), 255]
}

impl Vram {
    pub fn at(&self, x: usize, y: usize) -> u16 {
        self.0.get((y & 511) * 1024 + (x & 1023)).copied().unwrap_or_default()
    }
    fn set(&mut self, x: usize, y: usize, c: u16) {
        if let Some(p) = self.0.get_mut((y & 511) * 1024 + (x & 1023)) {
            *p = c;
        }
    }
    /// Copies a rectangle's pixels to `to`.
    pub fn copy(&mut self, from: Rect, to: (usize, usize)) {
        let old = self.clone();
        for y in 0..from.h {
            for x in 0..from.w {
                self.set(to.0 + x, to.1 + y, old.at(from.x + x, from.y + y));
            }
        }
    }
    /// Loads every TIM-family block of a file.
    pub fn load_all(&mut self, d: &[u8]) -> Result<Vec<Tim>> {
        let (mut o, mut l) = (0, vec![]);
        while o + 8 <= d.len() && d.get(o) != Some(&0) {
            let (t, next) = self.load(d, o)?;
            l.push(t);
            o = next;
        }
        Ok(l)
    }
    /// Loads one TIM-family block at `o`; returns it and the offset after it.
    pub fn load(&mut self, d: &[u8], mut o: usize) -> Result<(Tim, usize)> {
        let w = |o: usize| word(d, o);
        let (id, flags) = (w(o)?, w(o + 4)?);
        ensure!((0x10..=0x12).contains(&id), "bad TIM id {id:#x} at {o:#x}");
        o += 8;
        let mut t = Tim { depth: (flags & 7) as u32, clut: None, image: None };
        let kinds: &[bool] = match id {
            0x11 => &[true],
            0x10 if flags & 8 != 0 => &[true, false],
            _ => &[false],
        };
        for &clut in kinds {
            let (len, xy, wh) = (w(o)?, w(o + 4)?, w(o + 8)?);
            let r = Rect { x: xy & 0xffff, y: xy >> 16, w: wh & 0xffff, h: wh >> 16 };
            ensure!(r.x + r.w <= 1024 && r.y + r.h <= 512 && len >= 12, "TIM outside VRAM: {r:?}");
            let px = at(d, o + 12, r.w * r.h * 2)?;
            for (i, c) in px.as_chunks::<2>().0.iter().enumerate() {
                self.set(r.x + i % r.w, r.y + i / r.w, u16::from_le_bytes(*c));
            }
            *if clut { &mut t.clut } else { &mut t.image } = Some(r);
            o += len;
        }
        Ok((t, o))
    }
    /// Raw 15-bit texel through a texture page and CLUT, like the GPU does.
    pub fn texel(&self, tpage: u16, clut: u16, u: usize, v: usize) -> u16 {
        let (px, py) = ((tpage as usize & 15) * 64, (tpage as usize >> 4 & 1) * 256);
        let (cx, cy) = ((clut as usize & 63) * 16, clut as usize >> 6);
        match tpage >> 7 & 3 {
            0 => self.at(cx + (self.at(px + u / 4, py + v) as usize >> (u % 4 * 4) & 15), cy),
            1 => self.at(cx + (self.at(px + u / 2, py + v) as usize >> (u % 2 * 8) & 255), cy),
            _ => self.at(px + u, py + v),
        }
    }
    /// Decodes a whole image with palette row/column `pal`.
    pub fn image(&self, depth: u32, im: Rect, clut: Option<Rect>, pal: usize) -> (usize, usize, Vec<u8>) {
        let per = match depth {
            0 => 4,
            1 => 2,
            _ => 1,
        };
        let n = if depth == 0 { 16 } else { 256 };
        let mut out = Vec::with_capacity(im.w * per * im.h * 4);
        for y in 0..im.h {
            for x in 0..im.w * per {
                let raw = self.at(im.x + x / per, im.y + y) as usize;
                let c = match (per, clut) {
                    (1, _) => raw as u16,
                    (_, Some(c)) => {
                        let bits = 16 / per;
                        let i = raw >> (x % per * bits) & (n - 1);
                        let cols = (c.w / n).max(1);
                        self.at(c.x + pal % cols * n + i, c.y + pal / cols)
                    }
                    // no palette on disc: show indices as grey
                    _ => {
                        let i = raw >> (x % per * (16 / per)) & (n - 1);
                        let g = (i * 31 / (n - 1)) as u16;
                        0x8000 | g | g << 5 | g << 10
                    }
                };
                out.extend(rgba(c));
            }
        }
        (im.w * per, im.h, out)
    }
}

pub fn png(w: usize, h: usize, rgba: &[u8]) -> Result<Vec<u8>> {
    let mut v = vec![];
    let mut e = png::Encoder::new(&mut v, w as u32, h as u32);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::High);
    e.write_header()?.write_image_data(rgba)?;
    Ok(v)
}
