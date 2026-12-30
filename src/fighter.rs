//! A fighter: body, hair and cloth on its skeleton, every move as a clip, four costumes; and its shadow's shape.
#![allow(clippy::indexing_slicing)] // bones and parts, checked where the rig is read; `Value` objects
use crate::anim::{An1, Clip, Frame, Sim, Sphere};
use crate::bytes::{array, i16, word};
use crate::disc::{Files, exe_offset};
use crate::gltf::{self, Atlas, Glb, Skins};
use crate::math::{Place, SCALE, add, apply, euler, local, mul, position, quaternion};
use crate::{
    pack::Writer,
    tmd,
    vram::{self, Vram},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Disc folder and display name, in the game's own character order.
pub const FIGHTERS: [(&str, &str); 15] = [
    ("EIJI", "Eiji Shinjo"),
    ("KAYIN", "Kayin Amoh"),
    ("SOFIA", "Sofia"),
    ("RUNGO", "Rungo Iron"),
    ("FO", "Fo Fai"),
    ("MONDO", "Mondo"),
    ("DUKE", "Duke B. Rambert"),
    ("ELLIS", "Ellis"),
    ("GAIA", "Gaia"),
    ("TRACY", "Tracy"),
    ("CHAOS", "Chaos"),
    ("URANU", "Uranus"),
    ("PRINC", "Master"),
    ("VERMI", "Vermilion"),
    ("SHO", "Sho"),
];

/// Hair, cloth and the like (_H0.TMD): parent bones and resting transforms live in the executable.
struct Extra {
    bone: usize,
    turn: usize,
    rot: [i32; 3],
    pivot: [f64; 3],
    offset: [f64; 3],
}

fn byte(d: &[u8], o: usize) -> Result<usize> {
    array::<1>(d, o).map(|[b]| b.into())
}

fn extras(exe: &[u8], fighter: usize, count: usize) -> Result<Vec<Extra>> {
    let ptr = |o: usize| Ok::<_, anyhow::Error>(exe_offset(word(exe, o)?));
    let table = exe_offset(0x8019_a790) + fighter * 8;
    let (bones, items) = (ptr(table)?, ptr(table + 4)?);
    let bone = |i: usize| byte(exe, bones.wrapping_add(i));
    (0..count)
        .map(|i| {
            let h = |k: usize| i16(exe, items.wrapping_add(i * 24 + k * 2)).map(i32::from);
            let v = |k: usize| Ok::<_, anyhow::Error>([h(k)?, h(k + 1)?, h(k + 2)?]);
            let (rot, pivot, offset) = (v(0)?, v(4)?.map(f64::from), v(8)?.map(f64::from));
            Ok(Extra { bone: bone(i)?, turn: bone(0)?, rot, pivot, offset })
        })
        .collect()
}

/// What the game's action selector (0x80161fec) uses each move-table slot for.
pub fn label(map: usize, slot: usize) -> &'static str {
    match (map, slot) {
        (0, 0) => "Stand",
        (0, 1) => "Stand (tired)",
        (0, 2) => "Walk forward",
        (0, 3) => "Dash forward",
        (0, 4) => "Walk back",
        (0, 5) => "Dash back",
        (0, 6) => "Crouch down",
        (0, 7) => "Crouch",
        (0, 8) => "Stand up",
        (0, 9 | 10) => "Crouch walk",
        (0, 11..=16) => "Sidestep",
        (0, 17) => "Jump",
        (0, 18) => "Jump forward",
        (0, 19) => "Jump back",
        (0, 22..=26) => "Fall",
        (0, 27..=30) => "Turn",
        (0, 31..=54) => "Hit standing",
        (0, 55..=78) => "Hit crouching",
        (0, 79..=80) => "Hit on ground",
        (0, 81..=92) => "Hit special",
        (0, 93..=108) => "Hit in air",
        (0, 109..=120) => "Get up",
        (0, 121 | 122) => "Taunt",
        (0, 124..=129) => "Guard",
        (0, 134 | 135) => "Ring edge",
        (0, 147) => "Dizzy",
        (0, _) => "Intro / win / lose",
        (1, _) => "Landing",
        (2, 0..=15) => "Attack",
        (2, 16..=23) => "Air attack",
        (2, 24..=27) => "Dash attack",
        (2, 28..=35) => "Back attack",
        (2, 36 | 37) => "Ground attack",
        (2, 38 | 39) => "Throw",
        (2, 42..=73) => "Special",
        (2, 74..) => "Air special",
        (2, _) => "Attack",
        _ => "Thrown",
    }
}

/// What the clips launch: the fighter's records up to the last one a clip names, and the sprites they show.
fn shots(files: &Files, w: &mut Writer, idx: usize, count: usize, vram: &Vram) -> Result<(Vec<Value>, Vec<Value>)> {
    let exe = files.exe()?;
    let table = |at: usize| Ok::<_, anyhow::Error>(exe_offset(word(exe, exe_offset(at) + idx * 4)?));
    let (records, looks) = (table(0x801b_3770)?, table(0x8019_e304)?);
    let mut sprites = vec![Value::Null; 32];
    let mut vram = vram.clone();
    vram.load_all(files.get("TIM/EFFECT0.TIM")?)?;
    let mut shots = vec![];
    for k in 0..count {
        let r = records + k * 36;
        let (n, long) =
            (|i: usize| i16(exe, r + i * 2), |i: usize| Ok::<_, anyhow::Error>(word(exe, r + i * 4)? as i32));
        let place = |v: i32| f64::from(v) * SCALE;
        let look = n(0)? as u16;
        let sprite = usize::from(look & 31);
        if sprites[sprite].is_null() {
            sprites[sprite] = sprite_strip(exe, looks + sprite * 36, &vram)
                .and_then(|(png, add)| {
                    let file = format!("textures/effects/{}_{sprite:02}.png", FIGHTERS[idx].0.to_lowercase());
                    Ok(json!({"file": w.save(file, &png)?, "add": add}))
                })
                .with_context(|| format!("sprite {sprite}"))?;
        }
        shots.push(json!({
            "sprite": sprite, "flags": look & !31, "ticks": n(1)?, "speed": place(n(2)?.into()),
            "rise": -place(n(3)?.into()), "turn": n(4)?, "size": place(n(5)?.into()), "guard": n(6)?,
            "damage": n(7)?, "effect": n(8)?, "at": [place(long(5)?), -place(long(6)?), -place(long(7)?)],
            "radius": place(long(8)?),
        }));
    }
    Ok((shots, sprites))
}

/// The eight frames of a sprite side by side, and whether it adds its light.
fn sprite_strip(exe: &[u8], o: usize, vram: &Vram) -> Result<(Vec<u8>, bool)> {
    let n = |i: usize| crate::bytes::u16(exe, o + i);
    let clut = n(4)? >> 4 & 63 | n(6)? << 6;
    let page = n(8)? >> 6 & 15 | (n(10)? >> 8 & 1) << 4;
    let (wide, high) = (usize::from(n(16)?) + 1, usize::from(n(18)?) + 1);
    ensure!(wide <= 256 && high <= 256, "a sprite of {wide}x{high}");
    let mut px = Vec::with_capacity(wide * high * 32);
    for y in 0..high {
        for x in 0..wide * 8 {
            let at = o + 20 + x / wide * 2;
            px.extend(vram::rgba(vram.texel(page, clut, byte(exe, at)? + x % wide, byte(exe, at + 1)? + y)));
        }
    }
    Ok((vram::png(wide * 8, high, &px)?, byte(exe, o)? != 0))
}

/// From this command slot on.
const AIR_MOVES: usize = 74;

/// The motion of an attack that hits, and the frame from which it is not the one that misses.
fn after_hit(mut sim: Sim, action: usize, missed: &Clip) -> Option<(Clip, usize)> {
    sim.hits = true;
    let hit = sim.play(action, 400).ok()?;
    let other = missed.frames.iter().zip(&hit.frames).position(|(a, b)| a.bone != b.bone);
    let shorter = missed.frames.len().min(hit.frames.len());
    let frame = other.or((missed.frames.len() != hit.frames.len()).then_some(shorter))?;
    Some((hit, frame))
}

/// The throw of each fighter, for those thrown.
pub fn throws(files: &Files) -> Result<Vec<Vec<Frame>>> {
    let throw = |(idx, &(dir, _)): (usize, &(&str, &str))| {
        let parts = tmd::parse(files.get(&format!("{dir}/{dir}_P0.TMD"))?)?.len();
        let an = An1::new(files.get(&format!("{dir}/{dir}.AN1"))?, idx, parts)?;
        let mut sim = Sim::new(&an)?;
        sim.play(*an.map(0).first().context("no moves")?, 400)?;
        Ok(match an.map(2).get(38) {
            Some(&a) => sim.play(a, 400)?.frames,
            None => vec![],
        })
    };
    FIGHTERS.iter().enumerate().map(throw).collect()
}

/// Converts fighter `idx`, or its shadow (_K0/_K1: the plain black twin the game projects onto the floor).
pub fn convert(files: &Files, w: &mut Writer, idx: usize, throws: &[Vec<Frame>], shadow: bool) -> Result<Value> {
    let &(dir, name) = FIGHTERS.get(idx).context("no such fighter")?;
    let f = |s: &str| format!("{dir}/{dir}{s}");
    let (body, extra) = if shadow { ("_K0.TMD", "_K1.TMD") } else { ("_P0.TMD", "_H0.TMD") };
    let objs = tmd::parse(files.get(&f(body))?)?;
    let more = if files.has(&f(extra)) { tmd::parse(files.get(&f(extra))?)? } else { vec![] };

    let mut base = Vram::default();
    for file in [f("_P0.PXL"), f("_P1.PXL"), format!("{dir}/E_{dir}.TIM")] {
        base.load_all(files.get(&file)?)?;
    }
    // the .CLT holds one palette block per costume
    let clt = files.get(&f("_P0.CLT"))?;
    let (mut o, mut sets) = (0, vec![]);
    while o + 8 <= clt.len() && !shadow {
        let mut v = base.clone();
        o = v.load(clt, o)?.1;
        ensure!(sets.len() < 16, "too many costumes");
        sets.push(v);
    }
    if shadow {
        sets.push(base.clone());
    }

    let mut g = Glb::default();
    let atlas = Atlas::new(objs.iter().chain(&more).flatten())?;
    let mut skins = Skins::new(&mut g, &atlas, &sets)?;
    let stem = dir.to_lowercase();
    let mut textures = vec![];
    if sets.len() > 1 {
        g.variants = (1..=sets.len()).map(|i| json!({"name": format!("Costume {i}")})).collect();
        for (i, s) in sets.iter().enumerate() {
            textures.push(w.save(format!("textures/fighters/{stem}_costume_{}.png", i + 1), &atlas.png(s)?)?);
        }
    }

    let an = An1::new(files.get(&f(".AN1"))?, idx, objs.len())?;
    let mut sim = Sim::new(&an)?;
    let &stand = an.map(0).first().context("no moves")?;
    let idle = sim.play(stand, 400)?;
    let rig = sim.rig_now().clone();
    let rest = idle.frames.first().context("no pose")?;
    let ready = sim;

    // one node per bone in the standing rig, one child node per body part
    let parent: Vec<Option<usize>> =
        (0..an.bones).map(|b| if b == 0 { None } else { Some(rig.parent[b].max(0) as usize) }).collect();
    // a place as seen from its parent's, or the scene's
    let within = |w: Place, parent: Option<Place>| parent.map_or(w, |p| local(w, p));
    let node =
        |name: String, (r, t): Place| json!({"name": name, "translation": position(t), "rotation": quaternion(&r)});
    for b in 0..an.bones {
        g.nodes.push(node(format!("bone_{b:02}"), within(rest.bone[b], parent[b].map(|p| rest.bone[p]))));
    }
    let link = |g: &mut Glb, p: usize, c: usize| match g.nodes[p]["children"].as_array_mut() {
        Some(l) => l.push(c.into()),
        None => g.nodes[p]["children"] = json!([c]),
    };
    for (b, p) in parent.iter().enumerate() {
        if let Some(p) = p {
            link(&mut g, *p, b);
        }
    }
    let home: Vec<usize> = rig.bone_of.iter().map(|&b| b.max(0) as usize).collect();
    for (i, ob) in objs.iter().enumerate() {
        let mesh = skins.mesh(&mut g, &atlas, ob, &format!("part_{i:02}"));
        let mut n = match rest.object[i] {
            Some(w) => node(format!("part_{i:02}"), local(w, rest.bone[home[i]])),
            None => json!({"name": format!("part_{i:02}"), "scale": [0, 0, 0]}),
        };
        if let Some(m) = mesh {
            n["mesh"] = m.into();
        }
        g.nodes.push(n);
        link(&mut g, home[i], an.bones + i);
    }
    // shortcut: hair and cloth hang at their resting angle, port 0x80167ff4 if they should swing
    let first = g.nodes.len();
    let mut hang: Vec<Place> = vec![];
    for (i, e) in extras(files.exe()?, idx, more.len())?.into_iter().enumerate() {
        // bones past the skeleton are earlier links of the chain
        let (pw, pn) = match e.bone.checked_sub(an.bones) {
            None => (rest.bone[e.bone], e.bone),
            Some(k) => {
                (*hang.get(k).with_context(|| format!("attachment {i} hangs from missing link {k}"))?, first + k * 2)
            }
        };
        let r = mul(&rest.bone.get(e.turn).context("bad attachment bone")?.0, &euler(e.rot));
        let w = (r, add(pw.1, apply(&pw.0, e.pivot)));
        hang.push(w);
        g.nodes.push(node(format!("link_{i:02}"), local(w, pw)));
        link(&mut g, pn, first + i * 2);
        let mut n = json!({"name": format!("extra_{i:02}"), "translation": position(e.offset)});
        if let Some(m) = skins.mesh(&mut g, &atlas, &more[i], &format!("extra_{i:02}")) {
            n["mesh"] = m.into();
        }
        g.nodes.push(n);
        link(&mut g, first + i * 2, first + i * 2 + 1);
    }

    let mut names: BTreeMap<usize, String> = BTreeMap::new();
    for m in 0..5 {
        for (slot, a) in an.map(m).into_iter().enumerate() {
            names.entry(a).or_insert_with(|| label(m, slot).into());
        }
    }
    let exe = files.exe()?;
    let damages = exe_offset(word(exe, exe_offset(0x801b_3b2c) + idx * 4)?);
    let mut clip_of: BTreeMap<usize, usize> = BTreeMap::new();
    let mut failed = vec![];
    let commands = an.map(2);
    let mut launched = 0;
    let mut clips = vec![];
    for (&a, label) in &names {
        if shadow && a != stand {
            continue;
        }
        let thrower = an.map(3).iter().position(|&t| t == a).and_then(|n| throws.get(n)).map_or(&[][..], Vec::as_slice);
        let mut sim = ready.clone();
        // the moves of who jumps begin as high as a jump goes and end on the floor
        if commands.iter().skip(AIR_MOVES).any(|c| *c == a) && commands.iter().take(AIR_MOVES).all(|c| *c != a) {
            sim.height = 2. / SCALE;
        }
        let plain = match sim.clone().play_thrown(a, 400, thrower) {
            Ok(c) => c,
            Err(e) => {
                failed.push(json!({"id": a, "label": label, "error": format!("{e:#}")}));
                continue;
            }
        };
        // some moves go on in another way once they hit
        let hit = commands.contains(&a).then(|| after_hit(sim.clone(), a, &plain)).flatten();
        let title = format!("{a:03} {label}");
        let follows = hit.map(|(clip, frame)| (format!("{title}, after a hit"), clip, Some(frame)));
        for (title, mut clip, follows) in std::iter::once((title, plain, None)).chain(follows) {
            for attack in &mut clip.attacks {
                attack.damage = byte(exe, damages.wrapping_add(attack.damage))?;
            }
            launched = clip.shots.iter().fold(launched, |n, s| n.max(s.2.max(-1) + 1));
            for (_, harm) in &mut clip.harm {
                *harm = byte(exe, exe_offset(0x801b_3b18) + *harm)?;
            }
            let mut tracks: Vec<(usize, gltf::Track)> = vec![];
            for b in 0..an.bones {
                tracks.push((
                    b,
                    clip.frames
                        .iter()
                        .map(|f| {
                            let (r, t) = within(f.bone[b], parent[b].map(|p| f.bone[p]));
                            (position(t), quaternion(&r), true)
                        })
                        .collect(),
                ));
            }
            for i in 0..objs.len() {
                let mut last = ([0.; 3], [0., 0., 0., 1.]);
                tracks.push((
                    an.bones + i,
                    clip.frames
                        .iter()
                        .map(|f| {
                            if let Some(w) = f.object[i] {
                                let (r, t) = local(w, f.bone[home[i]]);
                                last = (position(t), quaternion(&r));
                            }
                            (last.0, last.1, f.object[i].is_some())
                        })
                        .collect(),
                ));
            }
            let before = g.animations.len();
            gltf::add_clip(&mut g, &title, &tracks, &clip);
            if g.animations.len() > before {
                let mut entry = json!({"name": title, "group": label, "frames": clip.frames.len(), "loop": clip.loop_start.is_some()});
                match follows {
                    Some(frame) => entry["follows"] = json!([clip_of.get(&a), frame]),
                    None => _ = clip_of.insert(a, clips.len()),
                }
                clips.push(entry);
            }
        }
    }
    g.extras = json!({"source": f(body), "fps": 30});
    if !shadow {
        let on = |(on, radius): Sphere| match on {
            1.. => json!([format!("bone_{on:02}"), f64::from(radius) * SCALE]),
            _ => json!([format!("part_{:02}", -1 - i32::from(on)), f64::from(radius) * SCALE]),
        };
        let [body, upper, lower, attack] = an.spheres()?.map(|l| l.into_iter().map(on).collect::<Vec<_>>());
        g.extras["spheres"] = json!({"body": body, "upper": upper, "lower": lower, "attack": attack});
    }
    let triangles: usize = objs.iter().chain(&more).flatten().map(|p| p.v.len() - 2).sum();
    let file = w.save(format!("models/{}/{stem}.glb", if shadow { "shadows" } else { "fighters" }), &g.finish()?)?;
    let mut info = json!({"id": dir, "name": name, "file": file, "triangles": triangles,
        "parts": objs.len() + more.len(), "costumes": sets.len(), "textures": textures, "clips": clips, "failed": failed});
    if !shadow {
        info["health"] = word(exe, exe_offset(0x8019_a0b8) + idx * 4)?.into();
        let (shots, sprites) = shots(files, w, idx, launched as usize, &base)?;
        (info["shots"], info["sprites"]) = (shots.into(), sprites.into());
        info["commands"] = an.map(2).iter().map(|a| json!(clip_of.get(a))).collect();
    }
    Ok(info)
}
