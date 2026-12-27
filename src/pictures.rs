//! The disc's TIM pictures as PNG. 4-bit sheets mix palettes, so they are shown once per palette in a grid.
use crate::vram::{self, Rect, Vram};
use crate::{disc::Files, pack::Writer};
use anyhow::Result;
use serde_json::{Value, json};

/// The pictures' files, without the backdrops (`arena.rs`).
pub fn files<'a>(files: &'a Files) -> impl Iterator<Item = &'a str> {
    files.names().filter(|f| f.ends_with(".TIM") && !f.ends_with("_B.TIM"))
}

/// The palettes of a 4-bit picture, without those empty or met before.
fn palettes(v: &Vram, c: Rect) -> Vec<usize> {
    let cols = c.w / 16;
    let mut seen = vec![];
    let fresh = |&p: &usize| {
        let k: Vec<u16> = (0..16).map(|i| v.at(c.x + p % cols * 16 + i, c.y + p / cols)).collect();
        let fresh = k.iter().any(|&x| x != 0) && !seen.contains(&k);
        seen.push(k);
        fresh
    };
    // (the disc's have 16 at most; a damaged file could ask for thousands)
    (0..(cols * c.h).min(256)).filter(fresh).collect()
}

pub fn convert(files: &Files, w: &mut Writer, name: &str) -> Result<Vec<Value>> {
    let mut v = Vram::default();
    let mut out = vec![];
    for (n, t) in v.load_all(files.get(name)?)?.into_iter().enumerate() {
        let Some(im) = t.image else { continue };
        let pals = match (t.depth, t.clut) {
            (0, Some(c)) => palettes(&v, c),
            _ => vec![0],
        };
        let tiles: Vec<_> = pals.iter().map(|&p| v.image(t.depth, im, t.clut, p)).collect();
        let Some(&(tw, th, _)) = tiles.first().filter(|t| t.0 * t.1 > 0) else { continue };
        let cols = (1..tiles.len()).find(|c| c * c >= tiles.len()).unwrap_or(tiles.len());
        let mut px = vec![];
        for row in tiles.chunks(cols) {
            for y in 0..th {
                for col in 0..cols {
                    let line = row.get(col).and_then(|t| t.2.get(y * tw * 4..(y + 1) * tw * 4));
                    px.extend_from_slice(line.unwrap_or(&vec![0; tw * 4]));
                }
            }
        }
        let mut stem = name.rsplit('/').next().unwrap_or(name).trim_end_matches(".TIM").to_lowercase();
        let group = match name {
            _ if name.starts_with("TIM/") => "Interface",
            _ if stem.starts_with("e_") => "Effects",
            _ => "Arena textures",
        };
        if n > 0 || stem == "psels0" {
            stem += &format!("_{n:02}");
        }
        let png = vram::png(tw * cols, th * tiles.len().div_ceil(cols), &px)?;
        let file = w.save(format!("textures/sheets/{stem}.png"), &png)?;
        out.push(json!({"file": file, "name": stem, "group": group, "size": [tw, th], "palettes": tiles.len(), "source": name}));
    }
    Ok(out)
}
