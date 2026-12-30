//! The pack end to end. Without the disc: a disc of another game gives an error and leaves the output as it was. With it
//! (`TOSHINDEN2_DISC`: the image, in any format the converter reads): what it holds, every file the manifest names, the
//! same bytes with one thread and with several, and its files cut short or changed never a panic.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use ok_converter_common::disc::{Disc, Folder};
use ok_converter_common::io::{Ctx, DiscFile, Entry, ReadSeek, Vfs};
use ok_toshinden2_converter::anim::{An1, Sim};
use ok_toshinden2_converter::{arena, audio, disc::EXE, disc::Files, fighter, pack, pictures, tmd};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hasher};
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct Mem(String, Vec<u8>);

impl DiscFile for Mem {
    fn name(&self) -> String {
        self.0.clone()
    }
    fn open(&self) -> anyhow::Result<Box<dyn ReadSeek>> {
        Ok(Box::new(std::io::Cursor::new(self.1.clone())))
    }
}

/// Image files in memory.
struct MemFolder(Vec<Mem>);

impl Folder for MemFolder {
    fn files(&self) -> Vec<(String, u64)> {
        self.0.iter().map(|f| (f.0.clone(), f.1.len() as u64)).collect()
    }
    fn file(&self, name: &str) -> Option<Arc<dyn DiscFile>> {
        self.0.iter().find(|f| f.0 == name).map(|f| Arc::new(f.clone()) as Arc<dyn DiscFile>)
    }
}

/// A pack in memory: each file's size and hash, and the manifest whole.
#[derive(Default)]
struct Hashed(Mutex<BTreeMap<String, (usize, u64)>>, Mutex<Vec<u8>>);

impl Vfs for Hashed {
    fn read(&self, path: &str) -> anyhow::Result<Vec<u8>> {
        anyhow::ensure!(path == "manifest.json" && self.exists(path), "no {path}");
        Ok(self.1.lock().unwrap().clone())
    }
    fn write(&self, path: &str, data: &[u8]) -> anyhow::Result<()> {
        let mut h = DefaultHasher::new();
        h.write(data);
        let old = self.0.lock().unwrap().insert(path.into(), (data.len(), h.finish()));
        assert!(old.is_none(), "{path} was written twice");
        if path == "manifest.json" {
            *self.1.lock().unwrap() = data.to_vec();
        }
        Ok(())
    }
    fn exists(&self, path: &str) -> bool {
        self.0.lock().unwrap().contains_key(path)
    }
    fn list(&self, _: &str) -> anyhow::Result<Vec<Entry>> {
        Ok(Vec::new())
    }
    fn remove_all(&self, path: &str) -> anyhow::Result<()> {
        self.0.lock().unwrap().retain(|p, _| !p.starts_with(path));
        Ok(())
    }
}

fn put(b: &mut Vec<u8>, at: usize, data: &[u8]) {
    b.resize(b.len().max(at + data.len()), 0);
    b[at..at + data.len()].copy_from_slice(data);
}

/// A disc whose one file is `name`.
fn disc(name: &str) -> Disc {
    let mut sectors = vec![vec![]; 21];
    put(&mut sectors[16], 1, b"CD001");
    put(&mut sectors[16], 158, &18u32.to_le_bytes());
    put(&mut sectors[16], 166, &2048u32.to_le_bytes());
    let mut r = vec![0u8; 33];
    put(&mut r, 2, &20u32.to_le_bytes());
    put(&mut r, 10, &2048u32.to_le_bytes());
    r[32] = name.len() as u8;
    r.extend(name.as_bytes());
    r[0] = r.len() as u8;
    sectors[18] = r;
    let mut image = vec![0; sectors.len() * 2352];
    for (i, s) in sectors.iter().enumerate() {
        put(&mut image, i * 2352 + 24, s);
    }
    let cue = "FILE \"a.bin\" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\n";
    Disc::open(&MemFolder(vec![Mem("d.cue".into(), cue.into()), Mem("a.bin".into(), image)]), "d.cue").unwrap()
}

fn convert(disc: &Disc, out: &Hashed, jobs: usize) -> anyhow::Result<Value> {
    pack::convert(&Ctx { out, log: &|_| {}, jobs }, disc)
}

#[test]
fn another_disc_is_an_error() {
    let out = Hashed::default();
    out.write("kept", b"a pack from before").unwrap();
    for (name, why) in [("SLUS_000.01;1", "not Battle Arena Toshinden 2 USA"), ("..\\A;1", "not Battle Arena")] {
        let e = convert(&disc(name), &out, 1).unwrap_err();
        assert!(format!("{e:#}").contains(why), "{e:#}");
    }
    // nothing was removed, nothing written; and that is no pack
    assert_eq!(out.0.lock().unwrap().len(), 1);
    assert!(pack::manifest(&out).is_none());
}

/// The player's disc, or `None`: the test does nothing.
fn real() -> Option<Disc> {
    let path = std::env::var_os("TOSHINDEN2_DISC")?;
    Some(Disc::open_path(Path::new(&path)).unwrap())
}

#[test]
fn the_whole_disc() {
    let Some(disc) = real() else { return };
    let (one, many) = (Hashed::default(), Hashed::default());
    let m = std::thread::scope(|s| {
        s.spawn(|| convert(&disc, &one, 1).unwrap());
        convert(&disc, &many, 4).unwrap()
    });
    let files = many.0.into_inner().unwrap();
    assert_eq!(one.0.into_inner().unwrap(), files);
    let list = |list: &str| m[list].as_array().unwrap();
    assert_eq!(pack::LISTS.map(|l| list(l).len()), [15, 15, 16, 15, 75, 35, 17, 15, 1, 276]);
    let moves = |key: &str| list("fighters").iter().map(|f| f[key].as_array().unwrap().len()).sum::<usize>();
    assert_eq!((moves("clips"), moves("failed"), moves("textures")), (3424, 0, 60));
    let banks = || list("sounds").iter().flat_map(|b| b["items"].as_array().unwrap());
    assert_eq!(banks().count(), 619);
    let named = pack::LISTS.iter().filter(|l| **l != "sounds").flat_map(|l| list(l)).chain(banks());
    for entry in named {
        for key in ["file", "sound", "texture", "backdrop"] {
            let Some(file) = entry.get(key) else { continue };
            assert!(files.contains_key(file.as_str().unwrap()), "{file} is not in the pack");
        }
    }
}

#[test]
fn attacks_name_known_spheres() {
    let Some(disc) = real() else { return };
    let files = Files::open(&disc).unwrap();
    let (mut attacking, mut windows) = (0, 0);
    for (i, (dir, _)) in fighter::FIGHTERS.iter().enumerate() {
        let parts = tmd::parse(files.get(&format!("{dir}/{dir}_P0.TMD")).unwrap()).unwrap().len();
        let an = An1::new(files.get(&format!("{dir}/{dir}.AN1")).unwrap(), i, parts).unwrap();
        let [_, _, _, hits] = an.spheres().unwrap();
        for action in an.map(2).into_iter().collect::<BTreeSet<_>>() {
            let clip = Sim::new(&an).unwrap().play(action, 400).unwrap();
            attacking += usize::from(!clip.attacks.is_empty());
            windows += clip.attacks.len();
            for a in &clip.attacks {
                assert!(a.from < a.to && a.to <= clip.frames.len(), "{dir} {action}: {a:?}");
                assert!(a.spheres.iter().all(|&s| usize::from(s) < hits.len()), "{dir} {action}: {a:?}");
            }
        }
    }
    assert_eq!((attacking, windows), (668, 1267));
}

/// Cuts data short or changes some of its bytes.
struct Damage(u32);

impl Damage {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.0 >> 8) as usize % n.max(1)
    }
    fn of(&mut self, d: &[u8], round: usize) -> Vec<u8> {
        let mut d = d.to_vec();
        if round.is_multiple_of(4) {
            d.truncate(self.next(d.len()));
        }
        for _ in 0..1 << (round % 10) {
            for i in [self.next(512.min(d.len())), self.next(d.len())] {
                let v = self.next(256) as u8;
                d.get_mut(i).into_iter().for_each(|b| *b = v);
            }
        }
        d
    }
}

// Damaged files give an error or something else, never a panic. A test for each kind: they run side by side.

fn damaged_models(first: usize) {
    let Some(disc) = real() else { return };
    let mut files = Files::open(&disc).unwrap();
    let mut damage = Damage(first as u32 + 1);
    for round in 0..15 {
        let i = (round * 2 + first) % 15;
        let dir = fighter::FIGHTERS[i].0;
        let parts = [".AN1", "_P0.TMD", ".AN1", "_H0.TMD", ".AN1", "_P0.CLT", "_P0.PXL"];
        let broken = [format!("{dir}/{dir}{}", parts[round % 7]), format!("{dir}/{dir}_F.TMD"), EXE.into()];
        for name in broken.iter().filter(|n| files.has(n)).cloned().collect::<Vec<_>>() {
            let good = files.get(&name).unwrap().to_vec();
            files.replace(&name, damage.of(&good, round));
            let out = Hashed::default();
            let mut w = pack::Writer::new(&out);
            if name.ends_with("_F.TMD") {
                let _ = arena::convert(&files, &mut w, i);
            } else {
                let _ = fighter::convert(&files, &mut w, i, &[], false);
            }
            files.replace(&name, good);
        }
    }
    for round in 0..12 {
        let _ = tmd::split(&damage.of(files.get("TMD/PSEL.TMD").unwrap(), round));
    }
}

#[test]
fn damaged_models_even() {
    damaged_models(0);
}

#[test]
fn damaged_models_odd() {
    damaged_models(1);
}

#[test]
fn damaged_pictures() {
    let Some(disc) = real() else { return };
    let mut files = Files::open(&disc).unwrap();
    let mut damage = Damage(3);
    for name in pictures::files(&files).map(str::to_string).collect::<Vec<_>>() {
        let good = files.get(&name).unwrap().to_vec();
        for round in 0..4 {
            files.replace(&name, damage.of(&good, round));
            let _ = pictures::convert(&files, &mut pack::Writer::new(&Hashed::default()), &name);
        }
    }
}

#[test]
fn damaged_sounds() {
    let Some(disc) = real() else { return };
    let files = Files::open(&disc).unwrap();
    let mut damage = Damage(4);
    for bank in ["EIJI/EIJI_F", "TSQ/COMSE", "TSQ/NAME", "DUKE/DUKE_V"] {
        let seq = files.get(&format!("{bank}.TSQ")).unwrap();
        let samples = files.get(&format!("{}.TVB", bank.replace("TSQ/", "TVB/"))).unwrap();
        for round in 0..24 {
            let (seq, samples) = (damage.of(seq, round), damage.of(samples, round));
            let Ok(samples) = audio::Bank::new(&samples) else { continue };
            for entry in audio::entries(&seq).into_iter().take(40) {
                let _ = audio::render(&seq, &samples, entry, 2);
            }
        }
    }
}

#[test]
fn the_thrown_stay_with_their_thrower() {
    let Some(disc) = real() else { return };
    let files = Files::open(&disc).unwrap();
    let throws = fighter::throws(&files).unwrap();
    let parts = tmd::parse(files.get("EIJI/EIJI_P0.TMD").unwrap()).unwrap().len();
    let an = An1::new(files.get("EIJI/EIJI.AN1").unwrap(), 0, parts).unwrap();
    // Uranus and Master throw nobody
    for (n, throw) in throws.iter().enumerate().take(11) {
        let mut sim = Sim::new(&an).unwrap();
        sim.play(0, 400).unwrap();
        let thrown = sim.play_thrown(an.map(3)[n], 400, throw).unwrap();
        let head = |f: &ok_toshinden2_converter::anim::Frame| f.bone[1].1;
        let gap = |a: [f64; 3], b: [f64; 3]| (a[0] - b[0]).hypot(a[2] - b[2]);
        let start = gap(head(&throw[0]), head(&thrown.frames[0]));
        assert!((120. ..400.).contains(&start), "{n}: {start} apart");
        let floor = head(thrown.frames.last().unwrap())[1];
        assert!((-60. ..0.).contains(&floor), "{n}: ends {floor} off the floor");
    }
}
