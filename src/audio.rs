//! SPU ADPCM banks (.TVB) and the game's sound sequencer (.TSQ).
use crate::bytes::{at, u16, word};
use anyhow::Result;
use ok_converter_common::psx::Pcm;

const RATE: usize = 44100;
/// The sequencer ticks once per 60 Hz frame.
const TICK: usize = RATE / 60;

struct Sample {
    pcm: Vec<i16>,
    /// loop start when the sample repeats
    repeat: Option<usize>,
    adsr: u32,
}

pub struct Bank(Vec<Sample>);

fn decode(d: &[u8], start: usize) -> (Vec<i16>, Option<usize>) {
    const F: [[i32; 2]; 5] = [[0, 0], [60, 0], [115, -52], [98, -55], [122, -60]];
    let (mut a, mut b, mut out, mut mark) = (0, 0, vec![], 0);
    for block in d.get(start..).unwrap_or_default().as_chunks::<16>().0 {
        let [head, flags, data @ ..] = block;
        let (shift, flags) = ((head & 15).min(12), *flags);
        let f = F.get(usize::from(head >> 4)).unwrap_or(&[122, -60]);
        if flags & 4 != 0 {
            mark = out.len();
        }
        for n in data.iter().flat_map(|b| [b & 15, b >> 4]).map(i32::from) {
            let s = ((n << 28 >> 16) >> shift) + ((a * f[0] + b * f[1] + 32) >> 6);
            let s = s.clamp(-32768, 32767);
            (a, b) = (s, a);
            out.push(s as i16);
        }
        if flags & 1 != 0 {
            return (out, (flags & 2 != 0).then_some(mark));
        }
    }
    (out, None)
}

impl Bank {
    pub fn new(d: &[u8]) -> Result<Bank> {
        at(d, 0, 2048)?;
        let sample = |i: usize| {
            let (pcm, repeat) = decode(d.get(2048..).unwrap_or_default(), word(d, i * 4)?);
            Ok(Sample { pcm, repeat, adsr: crate::bytes::u32(d, 1024 + i * 4)? })
        };
        Ok(Bank((0..256).map(sample).collect::<Result<_>>()?))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Attack,
    Decay,
    Sustain,
    Off,
}

/// The SPU envelope generator.
struct Env {
    phase: Phase,
    level: i32,
    wait: u32,
}

impl Env {
    fn step(&mut self, adsr: u32) -> i32 {
        let (lo, hi) = (adsr & 0xffff, adsr >> 16);
        let (exp, down, rate) = match self.phase {
            Phase::Attack => (lo & 0x8000 != 0, false, lo >> 8 & 0x7f),
            Phase::Decay => (true, true, (lo >> 4 & 15) << 2),
            Phase::Sustain => (hi & 0x8000 != 0, hi & 0x4000 != 0, hi >> 6 & 0x7f),
            Phase::Off => return self.level,
        };
        if self.wait > 0 {
            self.wait -= 1;
            return self.level;
        }
        let (shift, step) = ((rate >> 2) as i32, (rate & 3) as i32);
        let mut cycles = 1u32 << (shift - 11).max(0);
        let mut d = (if down { -8 + step } else { 7 - step }) << (11 - shift).max(0);
        if exp && !down && self.level > 0x6000 {
            cycles *= 4;
        }
        if exp && down {
            d = (d * self.level) >> 15;
        }
        self.wait = cycles - 1;
        self.level = (self.level + d).clamp(0, 0x7fff);
        match self.phase {
            Phase::Attack if self.level == 0x7fff => self.phase = Phase::Decay,
            Phase::Decay if self.level <= (((lo & 15) + 1) << 11) as i32 => self.phase = Phase::Sustain,
            _ => {}
        }
        self.level
    }
}

struct Chan {
    pc: Option<usize>,
    wait: i32,
    sample: usize,
    vol: i32,
    pan: [i32; 2],
    gain: [i32; 2],
    playing: bool,
    fading: bool,
    at: f64,
    pitch: u32,
    env: Env,
}

/// Script offsets per sound id; 0-priority entries are 24-channel tunes.
pub fn entries(seq: &[u8]) -> Vec<(bool, usize)> {
    let w = |o: usize| u16(seq, o).map_or(0, usize::from);
    // the table runs up to the first script it points at
    let (mut end, mut i) = (seq.len(), 0);
    while i * 4 + 4 <= end {
        if w(i * 4 + 2) > 0 {
            end = end.min(w(i * 4 + 2));
        }
        i += 1;
    }
    (0..end / 4).map(|i| (w(i * 4) == 0 && w(i * 4 + 2) != 0, w(i * 4 + 2))).collect()
}

/// Renders one sound to interleaved stereo. None when it is silent.
/// shortcut: SPU reverb and pitch interpolation differ slightly from hardware, port the Gaussian table if that matters.
pub fn render(seq: &[u8], bank: &Bank, entry: (bool, usize), max_seconds: usize) -> Option<Pcm> {
    let starts: Vec<usize> = if entry.0 {
        (0..24).filter_map(|i| Some(entry.1 + usize::from(u16(seq, entry.1 + i * 4 + 2).ok()?))).collect()
    } else {
        vec![entry.1]
    };
    let mut ch: Vec<Chan> = starts
        .into_iter()
        .map(|pc| Chan {
            pc: Some(pc),
            wait: 0,
            sample: 0,
            vol: 200,
            pan: [0x40; 2],
            gain: [0; 2],
            playing: false,
            fading: false,
            at: 0.,
            pitch: 0,
            env: Env { phase: Phase::Off, level: 0, wait: 0 },
        })
        .collect();
    let mut out: Vec<i32> = vec![];
    let mut silent = 0;
    for tick in 1..=max_seconds * 60 {
        for c in &mut ch {
            c.wait -= 1;
            let mut budget = 1000;
            while c.wait < 0 {
                budget -= 1;
                let Some(pc) = c.pc else { break };
                let (Some(&op), true) = (seq.get(pc), budget > 0) else {
                    (c.pc, c.fading) = (None, true);
                    break;
                };
                let b = |i: usize| seq.get(pc + i).copied().unwrap_or(0) as i32;
                let mut next = pc + 1;
                let mut note = None;
                match op {
                    0..=0x7f => c.wait = op as i32 - 1,
                    0x80..=0xdf => {
                        note = Some((256. * libm::pow(2., f64::from(op & 0x7f) / 12.)).round().min(16383.) as u32)
                    }
                    0xe0 => {
                        c.vol = b(1);
                        next += 1
                    }
                    0xe1 => {
                        c.pan = [b(1), b(2)];
                        next += 2
                    }
                    0xe2 => {
                        c.sample = b(1) as usize;
                        next += 1
                    }
                    0xe3 => next += 2,
                    0xe4 => {
                        c.pitch = (b(1) | b(2) << 8) as u32;
                        next += 2
                    }
                    0xe5 => {
                        note = Some((b(1) | b(2) << 8) as u32);
                        next += 2
                    }
                    0xf0 => c.fading = true,
                    0xf1 => next += 1,
                    0xf8 => next = (pc as i64 + 3 + (b(1) | b(2) << 8) as i16 as i64).max(0) as usize,
                    _ => {
                        (c.pc, c.fading) = (None, true);
                        break;
                    }
                }
                if let Some(p) = note {
                    (c.pitch, c.at, c.playing, c.fading) = (p, 0., true, false);
                    c.env = Env { phase: Phase::Attack, level: 0, wait: 0 };
                }
                c.pc = Some(next);
            }
            if !c.fading {
                c.gain = c.pan.map(|p| c.vol * p);
            } else if tick % 4 != 0 {
                c.gain = c.gain.map(|g| g / 2);
                c.playing &= c.gain != [0; 2];
            }
        }
        let mut mix = vec![[0i32; 2]; TICK];
        for c in ch.iter_mut().filter(|c| c.playing) {
            let Some(s) = bank.0.get(c.sample) else { continue };
            for mix in &mut mix {
                let mut k = c.at as usize;
                if k + 1 >= s.pcm.len() {
                    match s.repeat {
                        Some(r) if r + 1 < s.pcm.len() => {
                            c.at -= (s.pcm.len() - r) as f64;
                            c.at = c.at.max(r as f64);
                            k = c.at as usize;
                        }
                        _ => {
                            c.playing = false;
                            break;
                        }
                    }
                }
                let Some(&a) = s.pcm.get(k) else {
                    c.playing = false;
                    break;
                };
                let (a, b) = (f64::from(a), f64::from(s.pcm.get(k + 1).copied().unwrap_or(a)));
                let v = (a + (b - a) * c.at.fract()) * c.env.step(s.adsr) as f64 / 32768.;
                for (mix, gain) in mix.iter_mut().zip(c.gain) {
                    *mix += (v * gain as f64 / 16384.) as i32;
                }
                c.at += c.pitch as f64 / 4096.;
            }
        }
        silent = if mix.iter().flatten().all(|x| x.abs() < 8) { silent + 1 } else { 0 };
        out.extend(mix.into_iter().flatten());
        if ch.iter().all(|c| c.pc.is_none() && !c.playing) || silent > 180 {
            break;
        }
    }
    let peak = out.iter().map(|x| x.abs()).max()?;
    if peak < 64 {
        return None;
    }
    let end = out.iter().rposition(|x| x.abs() >= 8)? / 2 + 1;
    out.truncate(end * 2);
    // only turn down what would clip
    let k = (32000. / peak as f64).min(1.);
    let samples = out.iter().map(|&x| (f64::from(x) * k) as i16).collect();
    Some(Pcm { rate: RATE as u32, channels: 2, samples })
}

pub fn wav(pcm: &Pcm) -> Vec<u8> {
    let n = pcm.samples.len() as u32 * 2;
    let mut v = Vec::with_capacity(n as usize + 44);
    v.extend(b"RIFF");
    v.extend((n + 36).to_le_bytes());
    v.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    v.extend(pcm.rate.to_le_bytes());
    v.extend((pcm.rate * 4).to_le_bytes());
    v.extend(b"\x04\0\x10\0data");
    v.extend(n.to_le_bytes());
    v.extend(pcm.samples.iter().flat_map(|s| s.to_le_bytes()));
    v
}

#[test]
fn table_stops_at_first_script() {
    // two entries, script at 8, then bytes that look like smaller offsets
    let seq = [0x90, 0, 8, 0, 0, 0, 9, 0, 0xff, 0xff, 1, 0, 2, 0, 1, 0];
    assert_eq!(entries(&seq), [(false, 8), (true, 9)]);
}

#[test]
#[allow(clippy::indexing_slicing)]
fn adpcm_block() {
    // shift 0, no filter: nibbles 7 and -8 scale to the 16-bit range
    let mut b = [0u8; 16];
    b[1] = 1;
    b[2] = 0x87;
    let (p, r) = decode(&b, 0);
    assert_eq!((p.len(), p[0], p[1], p[2], r), (28, 0x7000, -0x8000, 0, None));
}
