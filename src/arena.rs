//! Models that do not move: the arenas in their sky, and the busts of the character select screen.
use crate::bytes::array;
use crate::disc::{Files, exe_offset};
use crate::fighter::FIGHTERS;
use crate::gltf::{self, Atlas, Glb, Skins};
use crate::pack::Writer;
use crate::{tmd, vram, vram::Rect, vram::Vram};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

/// The fighters' arenas, in their order, and the ending's.
pub const COUNT: usize = FIGHTERS.len() + 1;

/// Sky as the game layers it (0x80172218): flat colour, gradient, panorama strip, gradient, flat colour.
/// Row 256 is eye level.
#[allow(clippy::indexing_slicing)] // fields of a 0x2c byte record, colours 0..6
fn sky(exe: &[u8], stage: usize, strip: &[u8]) -> Result<Vec<u8>> {
    let r: [u8; 0x2c] = array(exe, exe_offset(0x8015_1100) + stage * 0x2c)?;
    let h = |k: usize| i16::from_le_bytes([r[k], r[k + 1]]) as i32;
    let base = h(0x1e) + 136;
    let (up, down) = (base + h(0x20), base + h(0x22));
    let (up_h, down_h, tall, first) = (r[0x24] as i32, r[0x25] as i32, r[0x26] as i32, r[0x27] as i32);
    let mix = |a: usize, b: usize, t: f64| -> [u8; 4] {
        std::array::from_fn(
            |c| if c == 3 { 255 } else { (r[a * 4 + c] as f64 * (1. - t) + r[b * 4 + c] as f64 * t) as u8 },
        )
    };
    let mut px = Vec::with_capacity(512 * 512 * 4);
    for y in 0..512 {
        let behind = if y < up - up_h {
            mix(0, 0, 0.)
        } else if y < up {
            mix(1, 2, (y - up + up_h) as f64 / up_h as f64)
        } else if y < down {
            mix(2, 3, 1.)
        } else if y < down + down_h {
            mix(3, 4, (y - down) as f64 / down_h as f64)
        } else {
            mix(5, 5, 0.)
        };
        let row = y - (base - tall) + first;
        for x in 0..512 {
            let i = (row.max(0) as usize * 512 + x) * 4;
            let hit = (base - tall..base).contains(&y) && strip.get(i + 3).is_some_and(|&a| a > 0);
            px.extend(if hit { array(strip, i)? } else { behind });
        }
    }
    Ok(px)
}

/// Writes the model and its texture; its part of the manifest.
fn model(
    w: &mut Writer,
    name: &str,
    objs: &[tmd::Object],
    v: &Vram,
    sky: Option<&[u8]>,
    source: &str,
) -> Result<Value> {
    let mut g = Glb::default();
    let atlas = Atlas::new(objs.iter().flatten())?;
    let mut skins = Skins::new(&mut g, &atlas, std::slice::from_ref(v))?;
    for (i, ob) in objs.iter().enumerate() {
        let Some(mesh) = skins.mesh(&mut g, &atlas, ob, &format!("part_{i:02}")) else { continue };
        // the select screen's busts lie on their backs
        let turn = if sky.is_none() { [0.5f64.sqrt(), 0., 0., 0.5f64.sqrt()] } else { [0., 0., 0., 1.] };
        g.nodes.push(json!({"name": format!("part_{i:02}"), "mesh": mesh, "rotation": turn}));
    }
    if let Some(png) = sky {
        gltf::add_backdrop(&mut g, png, 512.);
    }
    g.extras = json!({"source": source});
    let texture = w.save(format!("textures/{name}.png"), &atlas.png(v)?)?;
    let file = w.save(format!("models/{name}.glb"), &g.finish()?)?;
    let triangles: usize = objs.iter().flatten().map(|p| p.v.len() - 2).sum();
    let mut info = json!({"file": file, "texture": texture, "triangles": triangles, "parts": objs.len()});
    if let (Some(info), Some(_)) = (info.as_object_mut(), sky) {
        info.insert("tiles".into(), json!(atlas.tiles()));
    }
    Ok(info)
}

fn named(id: &str, name: &str, info: Value) -> Value {
    let mut all = json!({"id": id, "name": name});
    if let (Some(all), Value::Object(info)) = (all.as_object_mut(), info) {
        all.extend(info);
    }
    all
}

pub fn convert(files: &Files, w: &mut Writer, idx: usize) -> Result<Value> {
    let (dir, stem, name) = match FIGHTERS.get(idx) {
        Some((dir, name)) => (*dir, *dir, format!("{name}'s arena")),
        None => ("ENDING", "ENDIN", "Ending stage".into()),
    };
    let mut v = Vram::default();
    for part in ["F0", "F1"] {
        v.load_all(files.get(&format!("{dir}/{stem}_{part}.TIM"))?)?;
    }
    let back = v.load_all(files.get(&format!("{dir}/{stem}_B.TIM"))?)?;
    let back = back.first().context("no backdrop")?;
    let (width, height, px) = v.image(back.depth, back.image.context("a backdrop without pixels")?, back.clut, 0);
    ensure!((width, height) == (256, 256), "a backdrop of {width}x{height}");
    // the lower half goes on to the right of the upper: one strip that runs around the arena
    let (upper, lower) = px.split_at(px.len() / 2);
    let rows = upper.chunks(width * 4).zip(lower.chunks(width * 4));
    let strip: Vec<u8> = rows.flat_map(|(l, r)| [l, r].concat()).collect();
    let id = dir.to_lowercase();
    let backdrop = w.save(format!("textures/arenas/{id}_backdrop.png"), &vram::png(512, 128, &strip)?)?;
    let sky = vram::png(512, 512, &sky(files.exe()?, idx, &strip)?)?;
    let source = format!("{dir}/{stem}_F.TMD");
    let objs = tmd::parse(files.get(&source)?)?;
    let info = model(w, &format!("arenas/{id}"), &objs, &v, Some(&sky), &source)?;
    let mut arena = named(dir, &name, info);
    if let Some(arena) = arena.as_object_mut() {
        arena.insert("backdrop".into(), backdrop.into());
    }
    Ok(arena)
}

/// The select screen's busts.
pub fn select(files: &Files, w: &mut Writer) -> Result<Vec<Value>> {
    let models = tmd::split(files.get("TMD/PSEL.TMD")?);
    ensure!(models.len() == FIGHTERS.len(), "expected 15 select screen models, found {}", models.len());
    let (tims, mut o) = (files.get("TIM/PSELS0.TIM")?, 0);
    let mut out = vec![];
    for (objs, (dir, name)) in models.iter().zip(FIGHTERS) {
        let mut v = Vram::default();
        let (tim, next) = v.load(tims, o)?;
        o = next;
        // every model names the first texture's place, the game moves it to its own
        v.copy(tim.image.context("a texture without pixels")?, (512, 0));
        let colours: Rect = tim.clut.context("a texture without colours")?;
        v.copy(colours, (0, 480));
        out.push(named(
            dir,
            name,
            model(w, &format!("select/{}", dir.to_lowercase()), objs, &v, None, "TMD/PSEL.TMD")?,
        ));
    }
    Ok(out)
}
