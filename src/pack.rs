//! The pack made from the player's disc:
//!
//! ```text
//! manifest.json              {"pack": "toshinden2", "format", "source", "fingerprint", ...}, written last
//! models/fighters/<id>.glb   a fighter: its skeleton, every move as a clip, its costumes as material variants
//! models/shadows/<id>.glb    the shape of its shadow, standing
//! models/arenas/<id>.glb     an arena in its sky
//! models/select/<id>.glb     a bust of the character select screen
//! textures/                  PNG: the models' textures, the backdrops, the disc's pictures (sheets), and the sprites of
//!                            what fighters launch (effects), 8 frames side by side
//! sounds/<bank>/<id>.wav     the sound banks, each script played once
//! music/<name>.flac          the CD audio (track), the endings' (ending)
//! movies/opening.avi, .flac  the opening's pictures (Motion-JPEG) and sound
//! disc/<name>                the disc's own files as they are, the program among them, for a player that runs it
//! ```
//!
//! The manifest's lists: `fighters` and `shadows` [{id, name, file, triangles, parts, costumes, textures, clips, failed}]
//! (a fighter's `health`, `commands`: the clip of each slot, `shots`: what its clips' `extras.shots`, [frame, bone, shot],
//! launch, and `sprites`: [{file, add}] or null, how those look; docs/FORMATS.md),
//! `arenas` and `select` [{id, name, file, texture, triangles, parts}] (an arena's `backdrop`, and `tiles`: where its
//! texture's areas come from, as `Atlas::tiles` lists them), `images` [{file, name, group, size, palettes, source}],
//! `sounds` [{bank, items [{file, id, seconds, tune}], ids}], `music` and `endings` [{file, name, seconds}], `movies`
//! [{file, sound, name}], `disc` [{file, name, size}] (`name`: its path on the disc); a `file` is a path in the pack. A
//! bank's `ids` gives the item that plays a sound id, and a clip's `extras.sounds` in a fighter's glb names ids of the bank `<id>_f`. The
//! fingerprint (FNV-1a 64 of every file's path and bytes, in the order of the conversion) names the conversion.

use crate::disc::{self, Files, PRODUCT};
use crate::{arena, audio, fighter, pictures};
use anyhow::{Context, Result, anyhow};
use ok_converter_common::disc::Disc;
use ok_converter_common::io::{Ctx, Vfs};
use ok_converter_common::psx::{self, Pcm};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, btree_map::Entry};
use std::sync::atomic::{AtomicUsize, Ordering};

pub const KIND: &str = "toshinden2";
/// The pack's layout and content version: raised when a pack made before has to be made again.
pub const FORMAT: i64 = 3;
/// The manifest's lists.
pub const LISTS: [&str; 10] =
    ["fighters", "shadows", "arenas", "select", "images", "sounds", "music", "endings", "movies", "disc"];

/// The manifest of a finished pack of this game (of any format).
pub fn manifest(fs: &dyn Vfs) -> Option<Value> {
    let manifest: Value = serde_json::from_slice(&fs.read("manifest.json").ok()?).ok()?;
    (manifest.get("pack")? == KIND).then_some(manifest)
}

/// Converts the disc into a pack in `ctx.out`, emptied first. Returns the manifest. The output does not depend on
/// `ctx.jobs`; with 1 no thread is started.
pub fn convert(ctx: &Ctx, disc: &Disc) -> Result<Value> {
    let files = &Files::open(disc)?;
    ctx.log(&format!("[toshinden2] {}: {} files", disc.image, files.names().count()));
    ctx.out.remove_all("")?;

    // the longest jobs first; the manifest keeps their order within each list
    let throws = &fighter::throws(files)?;
    let mut jobs: Vec<Job> = vec![Box::new(move |w| movie(files, w))];
    for shadow in [false, true] {
        for (i, (dir, _)) in fighter::FIGHTERS.iter().enumerate() {
            let list = if shadow { "shadows" } else { "fighters" };
            jobs.push(Box::new(move |w| {
                let f = fighter::convert(files, w, i, throws, shadow).with_context(|| format!("{list}: {dir}"))?;
                w.add(list, f);
                Ok(())
            }));
        }
    }
    for t in disc.tracks.iter().filter(|t| t.audio) {
        jobs.push(Box::new(move |w| {
            let info =
                flac(w, &format!("track_{:02}", t.number), &format!("CD track {:02}", t.number), &disc::track(t)?)?;
            w.add("music", info);
            Ok(())
        }));
    }
    // (the disc fills the 16th channel with a copy of the first)
    for n in 0..15u8 {
        jobs.push(Box::new(move |w| {
            let sectors = files.sectors(&format!("MOVIE/ENDING{}.XA", n / 8), Some(n % 8))?;
            let info =
                flac(w, &format!("ending_{:02}", n + 1), &format!("Ending {:02}", n + 1), &psx::decode_xa(&sectors)?)?;
            w.add("endings", info);
            Ok(())
        }));
    }
    for i in 0..arena::COUNT {
        jobs.push(Box::new(move |w| {
            let a = arena::convert(files, w, i).with_context(|| format!("arena {i}"))?;
            w.add("arenas", a);
            Ok(())
        }));
    }
    jobs.push(Box::new(move |w| {
        let all = arena::select(files, w).context("the select screen")?;
        all.into_iter().for_each(|m| w.add("select", m));
        Ok(())
    }));
    for name in files.names().filter(|f| f.ends_with(".TSQ")) {
        jobs.push(Box::new(move |w| sounds(files, w, name).with_context(|| name.to_string())));
    }
    for name in pictures::files(files) {
        jobs.push(Box::new(move |w| {
            let all = pictures::convert(files, w, name).with_context(|| name.to_string())?;
            all.into_iter().for_each(|p| w.add("images", p));
            Ok(())
        }));
    }

    for name in files.names() {
        jobs.push(Box::new(move |w| {
            let data = files.get(name)?;
            let file = w.save(format!("disc/{name}"), data)?;
            w.add("disc", json!({"file": file, "name": name, "size": data.len()}));
            Ok(())
        }));
    }

    let mut fingerprint = FNV;
    let mut lists: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
    for w in run(ctx, &jobs)? {
        fingerprint = w.files.iter().fold(fingerprint, |h, f| fnv(h, &f.to_le_bytes()));
        w.entries.into_iter().for_each(|(list, entry)| lists.entry(list).or_default().push(entry));
    }
    let mut manifest = Map::new();
    manifest.insert("pack".into(), KIND.into());
    manifest.insert("format".into(), FORMAT.into());
    manifest.insert("source".into(), PRODUCT.into());
    manifest.insert("fingerprint".into(), format!("{fingerprint:016x}").into());
    for list in LISTS {
        manifest.insert(list.into(), lists.remove(list).unwrap_or_default().into());
    }
    let manifest = Value::Object(manifest);
    ctx.out.write("manifest.json", &serde_json::to_vec(&manifest)?)?;
    ctx.log(&format!("[toshinden2] {} fighters, {} arenas, {fingerprint:016x}", fighter::FIGHTERS.len(), arena::COUNT));
    Ok(manifest)
}

fn flac(w: &mut Writer, stem: &str, name: &str, pcm: &Pcm) -> Result<Value> {
    let file = w.save(format!("music/{stem}.flac"), &psx::flac(pcm)?)?;
    let seconds = pcm.samples.len() as f64 / f64::from(pcm.rate) / f64::from(pcm.channels);
    Ok(json!({"file": file, "name": name, "seconds": seconds}))
}

fn movie(files: &Files, w: &mut Writer) -> Result<()> {
    let sectors = files.sectors("MOVIE/OPAV00.STR", None)?;
    let file = w.save("movies/opening.avi".into(), &psx::str_to_avi(&sectors, 15, 95)?)?;
    let sound = w.save("movies/opening.flac".into(), &psx::flac(&psx::decode_xa(&sectors)?)?)?;
    w.add("movies", json!({"file": file, "sound": sound, "name": "Opening movie"}));
    Ok(())
}

fn sounds(files: &Files, w: &mut Writer, name: &str) -> Result<()> {
    let seq = files.get(name)?;
    let bank = audio::Bank::new(files.get(&name.replace("TSQ", "TVB"))?)?;
    let stem = name.rsplit('/').next().unwrap_or(name).trim_end_matches(".TSQ").to_lowercase();
    // several ids may play one script
    let mut done: BTreeMap<usize, usize> = BTreeMap::new();
    let (mut items, mut ids) = (vec![], Map::new());
    for (id, (tune, script)) in audio::entries(seq).into_iter().enumerate() {
        if let Entry::Vacant(first) = done.entry(script) {
            let Some(pcm) = audio::render(seq, &bank, (tune, script), if tune { 150 } else { 20 }) else { continue };
            first.insert(id);
            let file = w.save(format!("sounds/{stem}/{id:03}.wav"), &audio::wav(&pcm))?;
            items.push(json!({"file": file, "id": id, "seconds": pcm.samples.len() as f64 / 88200., "tune": tune}));
        }
        ids.insert(id.to_string(), json!(done.get(&script)));
    }
    if !items.is_empty() {
        w.add("sounds", json!({"bank": stem, "items": items, "ids": ids}));
    }
    Ok(())
}

type Job<'a> = Box<dyn Fn(&mut Writer) -> Result<()> + Sync + 'a>;

/// Writes a job's files and keeps its entries of the manifest.
pub struct Writer<'a> {
    out: &'a dyn Vfs,
    /// Each written file's hash, its path's first.
    files: Vec<u64>,
    entries: Vec<(&'static str, Value)>,
}

impl<'a> Writer<'a> {
    pub fn new(out: &'a dyn Vfs) -> Writer<'a> {
        Writer { out, files: vec![], entries: vec![] }
    }

    /// Writes a file and returns its path.
    pub fn save(&mut self, path: String, data: &[u8]) -> Result<String> {
        self.out.write(&path, data)?;
        self.files.push(fnv(fnv(FNV, path.as_bytes()), data));
        Ok(path)
    }

    fn add(&mut self, list: &'static str, entry: Value) {
        self.entries.push((list, entry));
    }
}

/// Runs the jobs on `ctx.jobs` threads; what they made, in the jobs' order.
fn run<'a>(ctx: &Ctx<'a>, jobs: &[Job]) -> Result<Vec<Writer<'a>>> {
    let (next, out) = (AtomicUsize::new(0), ctx.out);
    let work = || -> Result<Vec<(usize, Writer<'a>)>> {
        let mut done = vec![];
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(job) = jobs.get(i) else { return Ok(done) };
            let mut w = Writer::new(out);
            // the first failure leaves the other threads nothing to start
            job(&mut w).inspect_err(|_| next.store(jobs.len(), Ordering::Relaxed))?;
            done.push((i, w));
        }
    };
    let mut done = if ctx.jobs <= 1 {
        work()?
    } else {
        std::thread::scope(|s| {
            let threads: Vec<_> = (0..ctx.jobs.min(jobs.len())).map(|_| s.spawn(work)).collect();
            let joined = threads.into_iter().map(|t| t.join().map_err(|_| anyhow!("a conversion thread panicked"))?);
            joined.collect::<Result<Vec<_>>>()
        })?
        .into_iter()
        .flatten()
        .collect()
    };
    done.sort_by_key(|(i, _)| *i);
    Ok(done.into_iter().map(|(_, w)| w).collect())
}

const FNV: u64 = 0xcbf2_9ce4_8422_2325;

fn fnv(hash: u64, b: &[u8]) -> u64 {
    b.iter().fold(hash, |h, &c| (h ^ c as u64).wrapping_mul(0x0100_0000_01b3))
}
