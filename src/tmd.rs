//! Sony TMD models.
use crate::bytes::{array, at, i16, u16, word};
use anyhow::{Result, ensure};

pub struct Prim {
    pub v: Vec<[i16; 3]>,
    /// one normal per vertex; empty when the primitive ignores lighting
    pub n: Vec<[i16; 3]>,
    pub uv: Vec<[u8; 2]>,
    pub rgb: Vec<[u8; 3]>,
    pub tpage: u16,
    pub clut: u16,
    pub semi: bool,
    pub double: bool,
}

pub type Object = Vec<Prim>;

/// Words in a packet, by mode and flag bits (PsyQ "TMD primitive" tables).
fn packet_words(mode: u8, flag: u8) -> usize {
    let n: usize = if mode & 8 != 0 { 4 } else { 3 };
    let (lit, gour, tex) = (flag & 1 == 0, mode & 0x10 != 0, mode & 4 != 0);
    let uv = if tex { n } else { 0 };
    let col = if lit {
        if tex {
            0
        } else if flag & 4 != 0 {
            n
        } else {
            1
        }
    } else if gour {
        n
    } else {
        1
    };
    let idx = if !lit {
        n
    } else if gour {
        2 * n
    } else {
        n + 1
    };
    uv + col + idx.div_ceil(2)
}

pub fn parse(d: &[u8]) -> Result<Vec<Object>> {
    ensure!(word(d, 0)? == 0x41, "not a TMD");
    let base = 12;
    (0..word(d, 8)?)
        .map(|i| {
            let t = base + i * 28;
            let (va, vn, na, nn, pa, pn) =
                (word(d, t)?, word(d, t + 4)?, word(d, t + 8)?, word(d, t + 12)?, word(d, t + 16)?, word(d, t + 20)?);
            let vec3 = |a: usize, i: usize, n: usize| -> Result<[i16; 3]> {
                ensure!(i < n, "TMD index {i} out of {n}");
                let o = base + a + i * 8;
                Ok([i16(d, o)?, i16(d, o + 2)?, i16(d, o + 4)?])
            };
            let mut o = base + pa;
            let mut out = vec![];
            for _ in 0..pn {
                let [_, ilen, flag, mode] = array(d, o)?;
                let ilen = usize::from(ilen);
                o += 4;
                ensure!(
                    mode & 0xe0 == 0x20 && packet_words(mode, flag) == ilen,
                    "unknown TMD packet mode {mode:#x} flag {flag} len {ilen}"
                );
                let n = if mode & 8 != 0 { 4 } else { 3 };
                let (lit, gour, tex) = (flag & 1 == 0, mode & 0x10 != 0, mode & 4 != 0);
                let mut q = o;
                let (mut uv, mut tpage, mut clut) = (vec![], 0, 0);
                if tex {
                    clut = u16(d, q + 2)?;
                    tpage = u16(d, q + 6)?;
                    for k in 0..n {
                        uv.push(array(d, q + k * 4)?);
                    }
                    q += n * 4;
                }
                let ncol = if lit {
                    if tex {
                        0
                    } else if flag & 4 != 0 {
                        n
                    } else {
                        1
                    }
                } else if gour {
                    n
                } else {
                    1
                };
                let mut rgb: Vec<[u8; 3]> = (0..ncol).map(|k| array(d, q + k * 4)).collect::<Result<_>>()?;
                q += ncol * 4;
                // one colour is every corner's
                rgb.resize(n, rgb.first().copied().unwrap_or([128; 3]));
                let (mut v, mut nrm) = (vec![], Vec::<[i16; 3]>::new());
                for k in 0..n {
                    if lit && (gour || k == 0) {
                        nrm.push(vec3(na, u16(d, q)? as usize, nn)?);
                        q += 2;
                    } else if let (true, Some(&flat)) = (lit, nrm.first()) {
                        nrm.push(flat);
                    }
                    v.push(vec3(va, u16(d, q)? as usize, vn)?);
                    q += 2;
                }
                out.push(Prim { v, n: nrm, uv, rgb, tpage, clut, semi: mode & 2 != 0, double: flag & 2 != 0 });
                o += ilen * 4;
            }
            Ok(out)
        })
        .collect()
}

/// The models stored back to back in one file.
pub fn split(d: &[u8]) -> Vec<Vec<Object>> {
    let head = [0x41, 0, 0, 0, 0, 0, 0, 0];
    let model = |o: usize| {
        let whole = at(d, o, 8).ok()? == head && (1..200).contains(&word(d, o + 8).ok()?);
        whole.then(|| parse(d.get(o..).unwrap_or_default()).ok()).flatten()
    };
    (0..d.len()).step_by(4).filter_map(model).collect()
}

#[test]
fn packet_sizes_match_psyq() {
    for (mode, flag, len) in [
        (0x20, 0, 3),
        (0x20, 4, 5),
        (0x24, 0, 5),
        (0x28, 0, 4),
        (0x2c, 0, 7),
        (0x30, 0, 4),
        (0x34, 0, 6),
        (0x38, 0, 5),
        (0x3c, 0, 8),
        (0x21, 1, 3),
        (0x25, 1, 6),
        (0x29, 1, 3),
        (0x2d, 1, 7),
        (0x31, 1, 5),
        (0x35, 1, 8),
        (0x39, 1, 6),
        (0x3d, 1, 10),
    ] {
        assert_eq!(packet_words(mode, flag), len, "mode {mode:#x} flag {flag}");
    }
}
