//! .AN1 fighter data: rig tables, 8-byte-per-bone poses and the move bytecode.
//! Behaviour follows the game's own player (0x80165174 and the opcode table at 0x8019a808).
//! Units: 4096 = 360 degrees, 30 ticks per second, Y points down.
#![allow(clippy::indexing_slicing)] // bones and parts: checked where a rig is read; the rest: loop counters and masks
use crate::bytes;
use crate::math::{Place, V3, add, apply, euler, mul, sin_cos, sub, to_euler, transpose};
use anyhow::{Result, bail, ensure};
use std::collections::HashMap;

fn wrap(a: i32) -> i32 {
    (a << 20) >> 20
}

pub struct An1<'a> {
    d: &'a [u8],
    h: [usize; 8],
    /// The fighter's place in the game's order: some operations have exceptions for one.
    fighter: usize,
    pub bones: usize,
    pub objects: usize,
}

/// A sphere that hits or is hit: a bone (above 0) or an object (-1 the first, and so on), and its radius.
pub type Sphere = (i8, i16);

#[derive(Clone)]
pub struct Rig {
    pub parent: Vec<i16>,
    pub bone_of: Vec<i16>,
    pub offset: Vec<[i32; 3]>,
}

fn unpack(w: u32) -> [i32; 3] {
    [0, 10, 20].map(|s| ((w >> s) as i32) << 22 >> 20)
}

impl<'a> An1<'a> {
    pub fn new(d: &'a [u8], fighter: usize, objects: usize) -> Result<An1<'a>> {
        let mut h = [0; 8];
        for (i, h) in h.iter_mut().enumerate() {
            *h = bytes::word(d, i * 4)?;
        }
        let [bones] = bytes::array(d, 0x20)?;
        ensure!(bones > 0, "a fighter without bones");
        Ok(An1 { d, h, fighter, bones: bones.into(), objects })
    }
    /// The fighter's spheres: those that keep fighters apart, those that are hit on the upper and on the lower body,
    /// and those that hit.
    pub fn spheres(&self) -> Result<[Vec<Sphere>; 4]> {
        let count = |o: usize| Ok::<_, anyhow::Error>(usize::from(bytes::array::<1>(self.d, o)?[0]));
        let list = |o: usize, n: usize| -> Result<Vec<Sphere>> {
            let sphere = |i: usize| {
                let [_, on, lo, hi] = bytes::array(self.d, o + i * 4)?;
                let on = on as i8;
                let (known, place) = (if on > 0 { self.bones } else { self.objects + 1 }, on.unsigned_abs());
                ensure!(on != 0 && usize::from(place) < known, "a sphere on a missing part ({on})");
                Ok((on, i16::from_le_bytes([lo, hi])))
            };
            (0..n).map(sphere).collect()
        };
        let upper = 0x28 + count(0x26)? * 4;
        let lower = upper + 4 + count(upper)? * 4;
        let hits = lower + count(upper + 2)? * 4;
        // the last list has no count: its entries are of kind 4
        let n = (0..).take_while(|i| count(hits + i * 4).is_ok_and(|kind| kind == 4)).count();
        Ok([
            list(0x28, count(0x26)?)?,
            list(upper + 4, count(upper)?)?,
            list(lower, count(upper + 2)?)?,
            list(hits, n)?,
        ])
    }
    fn s16(&self, o: usize) -> Result<i32> {
        Ok(bytes::i16(self.d, o)?.into())
    }
    fn u32(&self, o: usize) -> Result<u32> {
        bytes::u32(self.d, o)
    }
    pub fn rig(&self, i: usize) -> Result<Rig> {
        let o = self.h[7] + i * 12;
        let (p, b, f) = (self.u32(o)? as usize, self.u32(o + 4)? as usize, self.u32(o + 8)? as usize);
        let r = Rig {
            parent: (0..self.bones).map(|i| Ok(self.s16(p + i * 2)? as i16)).collect::<Result<_>>()?,
            bone_of: (0..self.objects).map(|i| Ok(self.s16(b + i * 2)? as i16)).collect::<Result<_>>()?,
            offset: (0..self.objects).map(|i| Ok(unpack(self.u32(f + i * 4)?))).collect::<Result<_>>()?,
        };
        ensure!(
            r.parent.iter().chain(&r.bone_of).all(|&x| x < self.bones as i16),
            "rig {i} points outside the skeleton"
        );
        Ok(r)
    }
    /// The five action maps: moves, landings, commands, thrown (by each fighter), held.
    pub fn map(&self, i: usize) -> Vec<usize> {
        let start = self.h[i + 2];
        let end = self.h[1..8].iter().copied().filter(|&e| e > start).min().unwrap_or(self.d.len());
        (start..end).step_by(2).filter_map(|o| self.s16(o).ok()).filter(|&a| a >= 0).map(|a| a as usize).collect()
    }
    fn action(&self, i: usize) -> Result<usize> {
        let o = self.u32(self.h[1] + i * 4)? as usize;
        ensure!(o > 0x28 && o < self.d.len() && o.is_multiple_of(2), "action {i} has no script");
        Ok(o)
    }
}

#[derive(Clone)]
pub struct Frame {
    pub bone: Vec<Place>,
    /// None while the part is hidden
    pub object: Vec<Option<Place>>,
}

pub struct Clip {
    pub frames: Vec<Frame>,
    /// first tick of the loop when the script repeats forever
    pub loop_start: Option<usize>,
    /// (tick, sound id in the fighter's _F bank)
    pub sounds: Vec<(usize, i32)>,
    /// (tick, bone, which of the fighter's projectiles leaves it)
    pub shots: Vec<(usize, i32, i32)>,
    /// for each of those, the sound (of the _F bank) when it hits; 0 for none
    pub shot_sounds: Vec<i32>,
    pub attacks: Vec<Attack>,
    /// (tick, damage this fighter takes from the throw)
    pub harm: Vec<(usize, usize)>,
}

/// Ticks during which some of the fighter's spheres hit, once between them. A damage is a place in the game's tables until
/// `fighter.rs` looks it up.
#[derive(Clone, PartialEq, Debug)]
pub struct Attack {
    pub from: usize,
    /// the tick after the last
    pub to: usize,
    /// their places in the list of those that hit
    pub spheres: Vec<u8>,
    /// they also hit an opponent who is down
    pub ground: bool,
    /// the attack before goes on: a sphere that has hit does not hit again
    pub same: bool,
    pub damage: usize,
    /// where the push comes from, relative to the fighter's heading
    pub angle: i32,
    pub flags: u32,
    /// the sound (of the _F bank) when it hits; 0 for none
    pub sound: i32,
}

#[derive(Clone, Default)]
struct Group {
    on: i32,
    accel: i32,
    w: i32,
    total: i32,
}

#[derive(Clone)]
pub struct Sim<'a> {
    a: &'a An1<'a>,
    rig_id: i32,
    rig: Rig,
    rot: Vec<[i32; 3]>,
    pos: Vec<[f64; 3]>,
    flag: Vec<u8>,
    hidden: Vec<bool>,
    world: Option<Frame>,
    /// the thrower's motion while this fighter is thrown, and the tick
    thrower: &'a [Frame],
    now: usize,
    /// each attack meets the opponent, unguarded, as it begins
    pub hits: bool,
    /// how high it begins, in the disc's units
    pub height: f64,
    /// stand, tired stand, crouch
    neutral: Vec<usize>,
    // script
    pc: usize,
    action: usize,
    tick: i32,
    until: i32,
    count: i32,
    ret: usize,
    f1c: u32,
    f20: u32,
    f24: u32,
    f28: u32,
    f2e: u32,
    next: [i32; 4],
    land: (i32, i32),
    // attacking
    spheres: Vec<u8>,
    ground: bool,
    /// the spheres were just named: each may hit again
    armed: bool,
    damage: usize,
    angle: i32,
    /// what is heard when a blow hits, and when a projectile does
    sound: [i32; 2],
    // blending
    pose: usize,
    last_pose: usize,
    same_pose: bool,
    blend: i32,
    main: Group,
    group: [Group; 4],
    grouped: u8,
    // root motion
    heading: i32,
    walk: (i32, i32),
    air: (i32, i32),
    vy: i32,
    gravity: i32,
    dash: (i32, i32, i32, i32),
    turn: (i32, i32),
    anchor: Option<(i32, V3)>,
    /// for tests of repeat: (pc, count, f1c, f20, f24)
    seen: HashMap<(usize, i32, u32, u32, u32, usize), usize>,
}

enum Step {
    Wait,
    End,
    Loop(usize),
}

impl<'a> Sim<'a> {
    pub fn new(a: &'a An1<'a>) -> Result<Sim<'a>> {
        let n = a.bones;
        Ok(Sim {
            a,
            rig_id: -1,
            rig: a.rig(0)?,
            rot: vec![[0; 3]; n],
            pos: vec![[0.; 3]; n],
            flag: vec![0; n + 256],
            hidden: vec![false; a.objects + 256],
            world: None,
            thrower: &[],
            now: 0,
            hits: false,
            height: 0.,
            neutral: [0, 1, 7].iter().filter_map(|&i| a.map(0).get(i).copied()).collect(),
            pc: 0,
            action: 0,
            tick: 0,
            until: 0,
            count: 0,
            ret: 0,
            f1c: 0,
            f20: 0,
            f24: 0,
            f28: 0,
            f2e: 0,
            next: [0; 4],
            land: (0, 0),
            spheres: vec![],
            ground: false,
            armed: false,
            damage: 0,
            angle: 0,
            sound: [0; 2],
            pose: 0,
            last_pose: 0,
            same_pose: false,
            blend: 0,
            main: Group::default(),
            group: Default::default(),
            grouped: 0,
            heading: 0,
            walk: (0, 0),
            air: (0, 0),
            vy: 0,
            gravity: 0,
            dash: (0, 0, 0, 0),
            turn: (0, 0),
            anchor: None,
            seen: HashMap::new(),
        })
    }

    /// The flag words, in the order the opcodes name them.
    fn flags(&mut self, i: i32) -> &mut u32 {
        match i {
            0 => &mut self.f1c,
            1 => &mut self.f24,
            2 => &mut self.f20,
            3 => &mut self.f28,
            _ => &mut self.f2e,
        }
    }

    fn clear_groups(&mut self) {
        self.group = Default::default();
        self.flag.iter_mut().for_each(|f| *f &= 0xa0);
    }

    fn enter(&mut self, action: usize) -> Result<()> {
        self.pc = self.a.action(action)?;
        self.action = action;
        self.sound = [0; 2];
        self.tick = 0;
        self.until = 0;
        self.count = 0;
        self.clear_groups();
        self.grouped = 0;
        self.dash.0 = 0;
        self.turn = (0, 0);
        self.f20 &= 0xfffe7fd7;
        self.walk.1 = 0;
        self.anchor = None;
        self.spheres.clear();
        self.hidden.fill(false);
        Ok(())
    }

    /// Switching rigs keeps every part where it is and re-expresses it under its new parent.
    fn set_rig(&mut self, id: i32, keep: bool) -> Result<()> {
        let old = self.rig_id;
        let new = self.a.rig(id as usize)?;
        // let go: the root goes on from where the hold left it
        if self.held().is_some()
            && new.parent[0] >= -2
            && let Some(w) = &mut self.world
        {
            let (r, t) = w.bone[0];
            (self.heading, self.pos[0]) = (to_euler(&r)[1], t);
            self.rot[0] = [0, wrap(self.heading), 0];
            w.bone[0].0 = euler(self.rot[0]);
        }
        self.rig_id = id;
        for (i, f) in self.flag.iter_mut().enumerate().take(self.a.bones) {
            *f = if i == 0 { 0 } else { *f & 0xdf | 0x90 };
        }
        if keep && old >= 0 {
            for (o, &b) in new.bone_of.iter().enumerate() {
                if b >= 0 && self.rig.bone_of[o] == b && self.rig.parent[b as usize] == new.parent[b as usize] {
                    self.flag[b as usize] &= 0x6f;
                }
            }
        }
        let prev = std::mem::replace(&mut self.rig, new);
        let mut object_of = vec![None; self.a.bones];
        for (o, &b) in self.rig.bone_of.iter().enumerate() {
            if b >= 0 {
                object_of[b as usize] = Some(o);
            }
        }
        let mut hip = None;
        for i in 0..self.a.bones {
            if self.rig.parent[i] == 0 {
                self.flag[i] |= 0x20;
                hip = hip.or(Some(i));
            }
        }
        if let (Some(mut w), true) = (self.world.clone(), old >= 0) {
            let todo: Vec<usize> =
                hip.into_iter().chain((0..self.a.bones).rev().filter(|&i| keep && self.flag[i] & 0x10 != 0)).collect();
            for b in todo {
                self.rebase(b, &object_of, &prev, &mut w, 0);
            }
        }
        Ok(())
    }

    fn rebase(&mut self, b: usize, object_of: &[Option<usize>], prev: &Rig, w: &mut Frame, depth: usize) -> bool {
        self.flag[b] &= 0xef;
        let p = self.rig.parent[b];
        if p < 0 || depth > 64 {
            return false;
        }
        let p = p as usize;
        if self.flag[p] & 0x80 != 0 && !self.rebase(p, object_of, prev, w, depth + 1) {
            return false;
        }
        let Some(o) = object_of[b] else { return false };
        // a hidden part keeps following its old bone
        let pb = prev.bone_of[o];
        if pb < 0 {
            return false;
        }
        let Some(world) = &self.world else { return false };
        let (r, t) = world.bone[pb as usize];
        let at = add(t, apply(&r, prev.offset[o].map(f64::from)));
        let t = sub(at, apply(&r, self.rig.offset[o].map(f64::from)));
        let inv = transpose(&w.bone[p].0);
        self.rot[b] = to_euler(&mul(&inv, &r));
        self.pos[b] = apply(&inv, sub(t, w.bone[p].1));
        w.bone[b] = (r, t);
        self.flag[b] &= 0x7f;
        true
    }

    fn set_pose(&mut self, off: usize) {
        self.same_pose |= self.blend == 0 && self.last_pose == off;
        self.pose = off;
        if self.grouped == 2 {
            self.clear_groups();
            self.grouped = 0;
        }
    }

    fn script(&mut self, now: usize, clip: &mut Clip) -> Result<Step> {
        let a = self.a;
        self.same_pose = false;
        self.last_pose = self.pose;
        for _ in 0..4000 {
            let w = a.s16(self.pc)? & 0xffff;
            let p = self.pc + 2;
            if w & 0x8000 != 0 {
                match w {
                    0x8000 => self.until = a.s16(p)?,
                    0x8002 if self.same_pose => {
                        self.pc += 4;
                        self.same_pose = false;
                        self.last_pose = self.pose;
                        continue;
                    }
                    0x8001 | 0x8002 => self.until = self.tick + a.s16(p)?,
                    0x80ff => return Ok(Step::End),
                    _ => {
                        self.pc += 4;
                        continue;
                    }
                }
                self.pc += 4;
                if self.grouped == 1 {
                    self.grouped = 2;
                }
                let key = (self.pc, self.count, self.f1c, self.f20, self.f24, self.action);
                if let Some(&t) = self.seen.get(&key) {
                    return Ok(Step::Loop(t));
                }
                self.seen.insert(key, now);
                return Ok(Step::Wait);
            }
            let (op, var) = ((w & 0x3ff).min(0x71), w >> 10);
            let s = |i: usize| a.s16(p + i * 2);
            let long = |i: usize| a.u32(p + i * 2);
            let arg = |i: usize| -> Result<usize> { Ok(a.u32(p + i * 2)? as usize) };
            // operand words; jumps set `to`
            let mut len = match op {
                0 | 0x19 | 0x1a | 0x1b | 0x29 | 0x2e | 0x30 | 0x39 | 0x43 | 0x47 | 0x5b | 0x5e => 3,
                5..=0x13 | 0x1c..=0x20 | 0x27 | 0x4f | 0x54 | 0x56 | 0x63 => 3,
                0x21 | 0x28 | 0x31..=0x35 | 0x50 => 5,
                0x5f => 7,
                _ => 1,
            };
            let mut to = None;
            match op {
                0 => {
                    let n = s(0)?;
                    self.set_pose(arg(1)?);
                    if n >= 0 {
                        self.main = Group { on: 1, accel: 0, w: 100, total: n * 100 };
                        self.blend = n;
                    }
                }
                1 => {
                    let n = s(0)?;
                    if n < 0 {
                        self.rig_id = !self.rig_id;
                    } else {
                        if w == 0x801 && self.rig_id < 0 {
                            self.rig_id = !self.rig_id;
                        }
                        if self.rig_id != n {
                            self.set_rig(n, w != 0x401 && self.rig_id >= 0)?;
                        }
                    }
                }
                2 => to = Some(arg(1)?),
                3 => {
                    // continue as another action
                    let (act, dst) = (s(0)?, arg(1)?);
                    // handing over to standing or crouching is the end of a move
                    if now > 0 && self.action as i32 != act && self.neutral.contains(&(act as usize)) {
                        return Ok(Step::End);
                    }
                    self.action = act.max(0) as usize;
                    self.count = 0;
                    self.walk.1 = 0;
                    self.anchor = None;
                    self.turn = (0, 0);
                    self.hidden.fill(false);
                    to = Some(dst);
                }
                4 => {
                    self.tick = s(0)?;
                }
                5..=9 | 0xa..=0xe | 0xf..=0x13 | 0x1c..=0x20 => {
                    let v = long(1)?;
                    let r = self.flags(if op >= 0x1c { op - 0x1c } else { (op - 5) % 5 });
                    match op {
                        5..=9 => *r = v,
                        0xa..=0xe => *r |= v,
                        0xf..=0x13 => *r &= v,
                        _ => *r ^= v,
                    }
                }
                0x14 => self.f1c = 0,
                0x15 => self.f24 = 0,
                0x16 => self.f20 = 0,
                0x17 => self.f28 = 0,
                0x18 => self.f2e = 0,
                0x19 => self.walk = (s(0)?, s(1)?),
                0x1a => (self.gravity, self.vy) = (s(0)?, s(1)?),
                0x1b => {
                    let n = if self.count == 0 { s(0)? & 0xffff } else { self.count } - 1;
                    if n < 0 {
                        self.count = 0;
                    } else {
                        self.count = if n == 0 { -1 } else { n };
                        to = Some(arg(1)?);
                    }
                }
                0x21 => {
                    self.set_pose(arg(1)?);
                    self.blend = s(0)?;
                    self.main = Group { on: 1, accel: s(3)?, w: s(4)?, total: s(0)? * 100 };
                }
                0x22 => self.blend = s(0)?,
                0x23 => self.main.accel = s(0)?,
                0x24 => self.main.w = s(0)?,
                0x25 => self.main.total = s(0)?,
                0x26..=0x28 => {
                    if self.grouped == 2 {
                        self.clear_groups();
                    }
                    self.grouped = 1;
                    let bits = if var == 0x1f { 0x40 } else { var as u8 + 1 };
                    for &b in bytes::at(a.d, p, len * 2)? {
                        if b != 0 {
                            self.flag[b as usize] |= bits;
                        }
                    }
                }
                0x29 => self.group[var as usize & 3] = Group { on: 1, accel: s(1)?, w: s(2)?, total: s(0)? * 100 },
                0x2a..=0x2d => self.next[op as usize - 0x2a] = s(0)?,
                0x2e => {
                    if self.land.1 <= s(1)? {
                        self.land = (s(0)?, s(1)?);
                    }
                }
                0x30 => {
                    if (self.rig_id == s(0)?) == (var == 1) {
                        to = Some(arg(1)?);
                    }
                }
                0x31..=0x35 => {
                    let mask = long(1)?;
                    let r = self.flags(op - 0x31);
                    let set = *r & mask != 0;
                    if op == 0x33 || (set && var == 2) {
                        *r &= !mask;
                    }
                    if set == (var != 1) {
                        to = Some(arg(3)?);
                    }
                }
                0x36 => {
                    self.ret = p + 6;
                    to = Some(arg(1)?);
                }
                0x37 => {
                    if self.ret != 0 {
                        to = Some(std::mem::take(&mut self.ret));
                    }
                }
                0x38 => {
                    self.ret = p + 2;
                    to = Some(arg(3)?);
                }
                0x3a => self.walk.0 = s(0)?,
                0x3b => self.walk.1 = s(0)?,
                0x3c => self.gravity = s(0)?,
                0x3d => self.vy = s(0)?,
                0x3e => {
                    self.next[0] = s(0)?;
                }
                0x3f => {
                    self.dash = (s(0)?, s(1)?, s(2)? << 7, if var != 0 { s(3)? << 7 } else { 0 });
                    len = if var != 0 { 5 } else { 3 };
                }
                0x40 => self.dash.0 = s(0)?,
                0x41 => self.dash.1 = s(0)?,
                0x42 => *(if var == 0 { &mut self.dash.2 } else { &mut self.dash.3 }) = s(0)? << 7,
                0x5b => {
                    self.dash = (s(0)?, 0, s(1)? << 7, 0);
                    if (a.fighter, self.action) == (4, 0xbf) {
                        self.damage = 0x25;
                    }
                }
                0x43 => self.air = (s(0)?, s(1)?),
                0x44 => self.air.0 = s(0)?,
                0x45 => self.air.1 = s(0)?,
                0x46 => {
                    let n = s(0)?;
                    let id = if var == 0 { n } else { -n };
                    self.anchor = self.anchor_at(id).map(|v| (id, v));
                }
                0x49 => self.heading = wrap(self.heading + s(0)?),
                0x4b => {
                    self.turn.0 = s(0)?;
                    if var == 0 {
                        self.turn.1 = s(1)?;
                        len = 3;
                    }
                }
                0x4c => self.count = 0,
                0x4e..=0x50 | 0x5f => {
                    let list = bytes::at(a.d, p, len * 2)?.iter().take_while(|&&b| b < 0xfe);
                    self.ground = list.clone().any(|&b| b >= 0x80);
                    self.spheres = list.map(|&b| if b < 0x80 { b } else { 0xfd - b }).collect();
                    self.armed = true;
                }
                0x57 => self.angle = s(0)?,
                0x58 => self.damage = (s(0)? & 0xffff) as usize,
                0x5c => clip.sounds.push((now, s(0)?)),
                0x5e => {
                    clip.shots.push((now, s(0)?, s(1)?));
                    clip.shot_sounds.push(self.sound[1]);
                }
                0x5d => {
                    self.sound[usize::from(var != 0)] = s(0)? & 0xff;
                    if matches!((a.fighter, self.action), (0 | 1 | 7, 0xb6 | 0xb7)) {
                        self.damage = 0x1e;
                    }
                }
                0x60 => clip.harm.push((now, (s(0)? & 0xffff) as usize)),
                0x6a | 0x6b => {
                    let o = (s(0)? - 1).max(0) as usize;
                    if let Some(h) = self.hidden.get_mut(o) {
                        *h = op == 0x6b || !*h;
                    }
                }
                _ => {}
            }
            self.pc = to.unwrap_or(p + len * 2);
        }
        bail!("action {} never yields", self.action)
    }

    /// Notes the spheres that hit on this tick.
    fn strike(&mut self, now: usize, attacks: &mut Vec<Attack>) {
        let armed = std::mem::take(&mut self.armed);
        if self.spheres.is_empty() {
            return;
        }
        if armed && self.hits {
            self.f20 |= 0xc;
        }
        let (damage, angle, flags, sound) = (self.damage, self.angle, self.f28, self.sound[0]);
        let before = attacks.last_mut().filter(|a| !armed && a.to == now);
        let same = before.is_some();
        match before {
            Some(a) if (a.damage, a.angle, a.flags) == (damage, angle, flags) => {
                a.to += 1;
                // (some scripts name it after the blow is out)
                a.sound = if a.sound == 0 { sound } else { a.sound };
            }
            _ => {
                let (spheres, ground) = (self.spheres.clone(), self.ground);
                attacks.push(Attack { from: now, to: now + 1, spheres, ground, same, damage, angle, flags, sound });
            }
        }
    }

    fn anchor_at(&self, id: i32) -> Option<V3> {
        let w = self.world.as_ref()?;
        match id {
            0 => None,
            1.. => w.bone.get(id as usize).map(|b| b.1),
            _ => w.object.get((-id - 1) as usize)?.map(|b| b.1),
        }
    }

    fn blend_pose(&mut self) -> Result<()> {
        if self.blend == 0 || self.pose == 0 {
            return Ok(());
        }
        let snap = self.blend == 1;
        let mut left = self.a.bones - 1;
        for i in 1..self.a.bones {
            let o = self.pose + (i - 1) * 8;
            let (r, t) = (unpack(self.a.u32(o)?), unpack(self.a.u32(o + 4)?).map(f64::from));
            let f = self.flag[i];
            let g = if snap {
                None
            } else if f & 0xdf == 0 {
                Some(&self.main)
            } else if f & 0xc0 == 0 {
                Some(&self.group[((f & 0xcf) as usize).wrapping_sub(1) & 3]).filter(|g| g.on != 0)
            } else {
                None
            };
            let on_root = f & 0x20 != 0;
            // the hip's horizontal offset belongs to the root
            if on_root && (self.pos[i][0] != 0. || self.pos[i][2] != 0.) {
                let d = apply(&euler(self.rot[0]), [self.pos[i][0], 0., self.pos[i][2]]);
                self.pos[0][0] += d[0];
                self.pos[0][2] += d[2];
                self.pos[i][0] = 0.;
                self.pos[i][2] = 0.;
            }
            let k = match g {
                Some(g) if g.total != 0 => g.w as f64 / g.total as f64,
                _ => 1.,
            };
            let done = self.rot[i].map(wrap) == r.map(wrap) && self.pos[i] == t;
            for c in 0..3 {
                if !on_root || c == 1 {
                    self.pos[i][c] += (t[c] - self.pos[i][c]) * k;
                }
            }
            if k == 1. {
                self.rot[i] = r;
            } else {
                let mut from = self.rot[i];
                let near = |d: i32| (-3..=4).contains(&(wrap(d - 0x800)));
                if near(r[1] - from[1]) && near(r[2] - from[2]) {
                    from = [0x800 - from[0], r[1], r[2]];
                }
                self.rot[i] = std::array::from_fn(|c| wrap(from[c] + (wrap(r[c] - from[c]) as f64 * k).round() as i32));
            }
            if k == 1. || done {
                left -= 1;
                self.flag[i] &= 0x20;
            }
        }
        if snap || left == 0 {
            self.blend = 0;
            self.main = Group::default();
            self.group = Default::default();
            self.grouped = 0;
        } else {
            let old = self.main.w;
            self.main.w += self.main.accel;
            self.main.total -= old;
            self.blend = if self.main.w < self.main.total { self.blend - 1 } else { 1 };
            for g in self.group.iter_mut().filter(|g| g.on != 0) {
                let old = g.w;
                g.w += g.accel;
                g.total -= old;
                if g.total <= g.w {
                    *g = Group::default();
                }
            }
        }
        Ok(())
    }

    fn push(&mut self, angle: i32, dist: f64) {
        let (s, c) = sin_cos(angle);
        self.pos[0][0] += s * dist / 128.;
        self.pos[0][2] -= c * dist / 128.;
    }

    fn pose_world(&self) -> Frame {
        let n = self.a.bones;
        let mut bone: Vec<Option<Place>> = vec![None; n];
        fn go(s: &Sim, i: usize, out: &mut Vec<Option<Place>>, depth: usize) -> Place {
            if let Some(w) = out[i] {
                return w;
            }
            let (r, t) = (euler(s.rot[i]), s.pos[i]);
            let p = s.rig.parent[i];
            // -1 is the scene, -2 the fighter's root, -3 - n the opponent's bone n, which only a throw knows
            if let Some((hr, ht)) = s.held().filter(|_| i == 0) {
                let w = (mul(&hr, &r), add(ht, apply(&hr, t)));
                out[i] = Some(w);
                return w;
            }
            let p = if i == 0 || p == -1 { None } else { Some(p.max(0) as usize) };
            let w = match p {
                Some(p) if p != i && depth < 64 => {
                    let (pr, pt) = go(s, p, out, depth + 1);
                    (mul(&pr, &r), add(pt, apply(&pr, t)))
                }
                _ => (r, t),
            };
            out[i] = Some(w);
            w
        }
        let bone: Vec<Place> = (0..n).map(|i| go(self, i, &mut bone, 0)).collect();
        let object = (0..self.a.objects)
            .map(|o| {
                let b = self.rig.bone_of[o];
                if b < 0 || self.hidden[o] {
                    return None;
                }
                let (r, t) = bone[b as usize];
                Some((r, add(t, apply(&r, self.rig.offset[o].map(f64::from)))))
            })
            .collect();
        Frame { bone, object }
    }

    fn root_motion(&mut self) {
        // timed push: spends the remaining distance evenly over the remaining time
        let part = |time: i32, left: &mut i32| {
            let d = if time > 100 { *left * 100 / time } else { *left };
            *left -= d;
            d as f64
        };
        if self.dash.0 > 0 {
            let (d, side, at) =
                (part(self.dash.0, &mut self.dash.2), part(self.dash.0, &mut self.dash.3), self.heading + self.dash.1);
            self.dash.0 = (self.dash.0 - 100).max(0);
            self.push(at, d);
            self.push(at - 0x400, side);
        }
        if self.turn.0 > 0 {
            let d = if self.turn.0 > 100 { self.turn.1 * 100 / self.turn.0 } else { self.turn.1 };
            self.turn = ((self.turn.0 - 100).max(0), self.turn.1 - d);
            self.heading = wrap(self.heading + d);
        }
        self.push(self.heading + self.walk.0, self.walk.1 as f64);
        let y = self.pos[0][1];
        if self.vy != 0 || self.gravity != 0 || y < 0. {
            self.push(self.heading + self.air.0, self.air.1 as f64);
            if self.vy == 0 && self.gravity == 0 {
                self.gravity = if self.f1c & 0x100000 != 0 { 0x1000 } else { 0x400 };
            }
            self.pos[0][1] = y - self.vy as f64 / 128.;
            self.vy = (self.vy - self.gravity).max(-0x8000);
            if self.pos[0][1] >= 0. {
                self.pos[0][1] = 0.;
                (self.vy, self.gravity, self.air.1) = (0, 0, 0);
                self.land.1 = 0;
                self.f20 = self.f20 & 0xfffbffff | 0x2000000;
            } else if self.vy < 0 {
                self.f20 |= 0x80;
            }
        }
        self.rot[0] = [0, wrap(self.heading), 0];
    }

    /// Follow-up actions a script requests for itself.
    fn follow_up(&mut self) -> Option<usize> {
        let (f, block) = (self.f20, self.f24);
        let from = |m: usize, i: i32| self.a.map(m).get(i.max(0) as usize).copied();
        let hit = if f & 0x8000_0000 != 0 {
            Some(self.next[0].max(0) as usize)
        } else if f & 0x4000_0000 & !block != 0 {
            from(3, self.next[1])
        } else if f & 0x2000_0000 & !block != 0 {
            from(4, self.next[2])
        } else if f & 0x0800_0000 != 0 && block & 0x2000_0000 == 0 {
            from(0, self.next[3])
        } else if f & 0x0200_0000 != 0 && block & 0x0800_0000 == 0 {
            let to = (self.f1c & 0x100000 == 0).then(|| from(1, self.land.0)).flatten();
            self.f20 &= !0x0200_0080;
            self.land = (0, 0);
            return to;
        } else {
            return None;
        };
        self.f20 &= 0x37ffff;
        hit
    }

    /// Plays an action while another fighter, whose motion is given, throws this one.
    pub fn play_thrown(&mut self, action: usize, max: usize, thrower: &'a [Frame]) -> Result<Clip> {
        self.thrower = thrower;
        self.play(action, max)
    }

    /// The thrower's bone the root hangs on.
    fn held(&self) -> Option<Place> {
        let on = usize::try_from(-3 - self.rig.parent[0]).ok()?;
        self.thrower.get(self.now).or(self.thrower.last())?.bone.get(on).copied()
    }

    /// Plays one action to its end, its loop point, or `max` ticks.
    pub fn play(&mut self, action: usize, max: usize) -> Result<Clip> {
        self.seen.clear();
        (self.f1c, self.f20, self.f24, self.f28, self.f2e) = (0, 0, 0, 0, 0);
        (self.vy, self.gravity, self.land, self.air) = (0, 0, (0, 0), (0, 0));
        (self.damage, self.angle, self.armed) = (0, 0, false);
        self.enter(action)?;
        self.pos[0][1] = -self.height;
        let mut c = Clip {
            frames: vec![],
            loop_start: None,
            sounds: vec![],
            shots: vec![],
            shot_sounds: vec![],
            attacks: vec![],
            harm: vec![],
        };
        let mut ended = false;
        while c.frames.len() < max {
            let now = c.frames.len();
            self.now = now;
            if now > 0
                && let Some(n) = self.follow_up()
                && n != self.action
                && self.a.action(n).is_ok()
            {
                self.enter(n)?;
                ended = false;
            }
            let waited =
                self.blend == 0 && self.pc >= 4 && self.a.s16(self.pc - 4)? & 0xffff == 0x8002 && self.tick > 0;
            if !ended && (self.tick == self.until || waited) {
                match self.script(now, &mut c)? {
                    Step::Wait => {}
                    Step::End => ended = true,
                    // (one that dives repeats until the floor)
                    Step::Loop(t) if now > t && (self.height == 0. || self.pos[0][1] >= 0.) => {
                        c.loop_start = Some(t);
                        break;
                    }
                    Step::Loop(_) => {}
                }
            }
            self.strike(now, &mut c.attacks);
            self.blend_pose()?;
            let before = self.pos[0];
            self.root_motion();
            // a bone kept in its place goes along where the script itself moves the fighter
            if let Some((_, at)) = &mut self.anchor {
                (0..3).for_each(|i| at[i] += self.pos[0][i] - before[i]);
            }
            let mut f = self.pose_world();
            if let Some((id, at)) = self.anchor {
                self.world = Some(f.clone());
                if let Some(cur) = self.anchor_at(id) {
                    self.pos[0][0] += at[0] - cur[0];
                    self.pos[0][2] += at[2] - cur[2];
                    f = self.pose_world();
                }
            }
            self.world = Some(f.clone());
            c.frames.push(f);
            self.tick += 1;
            if ended && self.blend == 0 && self.pos[0][1] >= 0. {
                break;
            }
        }
        ensure!(!c.frames.is_empty(), "action {action} has no frames");
        Ok(c)
    }

    pub fn rig_now(&self) -> &Rig {
        &self.rig
    }
}

#[test]
fn packed_angles() {
    assert_eq!(unpack(0x3ff | 1 << 10 | 0x200 << 20), [-4, 4, -2048]);
    assert_eq!(wrap(0x900), 0x900 - 0x1000);
}

/// A fighter of one bone and one part, and a script that attacks twice.
#[test]
#[allow(clippy::unwrap_used)]
fn attacks_of_a_script() {
    let mut d = vec![0u8; 0x28];
    d[0x20] = 1;
    d[0x26] = 1;
    // a sphere of each kind on the part, two that hit
    d.extend([1, 0xff, 5, 0, 1, 0, 1, 0, 2, 0xff, 6, 0, 3, 0xff, 7, 0, 4, 0xff, 8, 0, 4, 0xff, 9, 1, 0, 0, 0, 0]);
    let words = |d: &mut Vec<u8>, w: &[u16]| {
        let at = d.len() as u32;
        d.extend(w.iter().flat_map(|w| w.to_le_bytes()));
        at.to_le_bytes()
    };
    let script = [
        [0x58, 7, 0x5d, 13, 0x45d, 11, 0x4e, 0xff00].as_slice(), // damage 7, sounds 13 and 11, sphere 0
        &[0x8001, 2, 8, 0, 0, 1],                                // two ticks, then flags 0x10000: the same attack
        &[0x8001, 1, 0x4e, 0xfffc],                              // a tick, then sphere 1, on the ground too
        &[0x8001, 1, 0x4e, 0xffff, 0x60, 3, 0x5e, 2, 5, 0, 0x80ff, 0],
    ];
    let start = words(&mut d, &script.concat());
    let actions = words(&mut d, &[u16::from_le_bytes([start[0], start[1]]), 0]);
    let map = words(&mut d, &[0, 0]);
    let (parent, zero) = (words(&mut d, &[0xffff, 0]), words(&mut d, &[0, 0]));
    let rig = words(&mut d, &[]);
    d.extend([parent, zero, zero].concat());
    d[4..8].copy_from_slice(&actions);
    for i in 2..7 {
        d[i * 4..i * 4 + 4].copy_from_slice(&map);
    }
    d[0x1c..0x20].copy_from_slice(&rig);

    let a = An1::new(&d, 0, 1).unwrap();
    assert_eq!(a.spheres().unwrap(), [vec![(-1, 5)], vec![(-1, 6)], vec![(-1, 7)], vec![(-1, 8), (-1, 265)]]);
    let clip = Sim::new(&a).unwrap().play(0, 20).unwrap();
    let attack = |from, to, sphere, ground, same, flags| Attack {
        from,
        to,
        spheres: vec![sphere],
        ground,
        same,
        damage: 7,
        angle: 0,
        flags,
        sound: 13,
    };
    let expected = [
        attack(0, 2, 0, false, false, 0),
        attack(2, 3, 0, false, true, 0x10000),
        attack(3, 4, 1, true, false, 0x10000),
    ];
    assert_eq!(clip.attacks, expected);
    assert_eq!(clip.harm, [(4, 3)]);
    assert_eq!((clip.shots, clip.shot_sounds), (vec![(4, 2, 5)], vec![11]));
}
