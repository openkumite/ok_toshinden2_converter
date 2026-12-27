//! The disc's files, read once and shared by the conversion's threads. The movie and the endings are streams of whole
//! sectors and stay on the disc until they are asked for.
use anyhow::{Context, Result, ensure};
use ok_converter_common::disc::{Disc, Iso, Track, sector::RAW};
use ok_converter_common::io::DiscFile;
use ok_converter_common::psx::Pcm;
use std::collections::BTreeMap;
use std::io::Read;

pub const PRODUCT: &str = "SLUS-00220";
pub const EXE: &str = "SLUS_00.220";
/// The silence before each audio track, two seconds.
const PREGAP: usize = 150 * RAW;

pub struct Files<'a> {
    track: &'a Track,
    files: BTreeMap<String, Vec<u8>>,
}

impl<'a> Files<'a> {
    /// Opens the disc's files, if it is this game's.
    pub fn open(disc: &'a Disc) -> Result<Files<'a>> {
        let track = disc.data()?;
        let mut iso = Iso::open(track)?;
        ensure!(iso.find(EXE).is_some(), "not Battle Arena Toshinden 2 USA ({PRODUCT}): the disc has no {EXE}");
        ensure!(track.whole_sectors(), "this image keeps no movie and music: use a .cue with its .bin, or a .chd");
        let mut files = BTreeMap::new();
        for (name, lba, size) in iso.files.clone().into_iter().filter(|f| !f.0.starts_with("MOVIE/")) {
            // the names become output paths
            let plain = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'.';
            let safe = name.split('/').all(|part| !part.starts_with('.') && part.bytes().all(plain));
            ensure!(safe, "unexpected file name {name:?} on the disc");
            ensure!(size <= 20_000_000, "{name} is too large ({size} bytes)");
            let data = iso.read_file(lba, size)?;
            ensure!(data.len() == size as usize, "{name} is cut short: the image may be incomplete");
            files.insert(name, data);
        }
        Ok(Files { track, files })
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }
    pub fn has(&self, name: &str) -> bool {
        self.files.contains_key(name)
    }
    pub fn get(&self, name: &str) -> Result<&[u8]> {
        self.files.get(name).map(Vec::as_slice).with_context(|| format!("the disc has no {name}"))
    }
    /// Puts a file in place of the disc's (the tests' damaged ones).
    pub fn replace(&mut self, name: &str, data: Vec<u8>) {
        self.files.insert(name.into(), data);
    }
    /// The game's program, whose tables are read by address (it is loaded at 0x8014e800, after a header of 0x800).
    pub fn exe(&self) -> Result<&[u8]> {
        self.get(EXE)
    }

    /// The whole sectors of a stream; `channel`: only those of one XA channel.
    pub fn sectors(&self, name: &str, channel: Option<u8>) -> Result<Vec<Vec<u8>>> {
        let mut iso = Iso::open(self.track)?;
        let (lba, size) = iso.find(name).with_context(|| format!("the disc has no {name}"))?;
        ensure!(size <= 200_000_000, "{name} is too large ({size} bytes)");
        let raw = iso.raw(lba.into(), size.div_ceil(2048).into())?;
        let wanted = |s: &&[u8; RAW]| channel.is_none_or(|c| s[17] == c);
        Ok(raw.as_chunks::<RAW>().0.iter().filter(wanted).map(|s| s.to_vec()).collect())
    }
}

/// The offset in the program's file of an address.
pub fn exe_offset(address: usize) -> usize {
    address.wrapping_sub(0x8014_e800).wrapping_add(0x800)
}

/// An audio track without the silence before it.
pub fn track(t: &Track) -> Result<Pcm> {
    let mut raw = vec![];
    t.open()?.read_to_end(&mut raw)?;
    let samples = raw.get(PREGAP..).with_context(|| format!("track {} is too short", t.number))?;
    let samples = samples.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
    Ok(Pcm { rate: 44100, channels: 2, samples })
}
