# The disc's formats

What the converter knows of the files of Battle Arena Toshinden 2 (PlayStation, USA, SLUS-00220), worked out from the data
and from `SLUS_00.220` (loaded at 0x8014e800, after a header of 0x800 bytes). Everything is little-endian, offsets are in
bytes, 4096 is a full turn, and y points down.

`X` is a fighter's folder: EIJI, KAYIN, SOFIA, RUNGO, FO, MONDO, DUKE, ELLIS, GAIA, TRACY, CHAOS, URANU, PRINC (Master),
VERMI, SHO, in the game's order.

| File | Content |
|---|---|
| `X/X_P0.TMD`, `X_H0.TMD` | the body; hair, cloth and the like (not every fighter) |
| `X/X_K0.TMD`, `X_K1.TMD` | the same as plain black shapes, for the shadow |
| `X/X_P0.PXL`, `X_P1.PXL` | texture pages (TIM image blocks) |
| `X/X_P0.CLT` | colours: one TIM palette block a costume, 4 in all |
| `X/X.AN1` | skeletons, poses and moves (`anim.rs`) |
| `X/E_X.TIM` | effect sprites |
| `X/X_F.TMD`, `X_F0.TIM`, `X_F1.TIM`, `X_B.TIM` | the arena, its textures and backdrop; the ending's are `ENDING/ENDIN_*` |
| `X/X_F.TSQ`, `.TVB`, `X_V.TSQ`, `.TVB` | sounds of the fight and of the victory (`audio.rs`) |
| `TIM/*`, `TSQ/*`, `TVB/*` | menus and fonts; the menus' and the referee's sounds |
| `TMD/PSEL.TMD`, `TIM/PSELS0.TIM` | the select screen's 15 busts, one after another, and their textures |
| `MOVIE/OPAV00.STR` | the opening: 320x240 at 15 frames a second, XA stereo |
| `MOVIE/ENDING0.XA`, `ENDING1.XA` | the endings' sound: 8 XA channels each; the 16th is the first again |

Textures are found the console's way: every block is loaded where its header says, into 1024x512 pixels of video memory,
and a primitive names its page and palette. Every bust names the first texture's place (page 512,0, colours 0,480).

## `.AN1` (`anim.rs`)

| Offset | Content |
|---|---|
| 0x00 | u32 the file's size |
| 0x04 | u32 offset of the actions' scripts: a u32 each |
| 0x08 to 0x18 | u32 offsets of five maps of i16 action numbers: moves, landings, commands, thrown (by each fighter), held |
| 0x1c | u32 offset of the rigs |
| 0x20 | u8 the number of bones |
| 0x26 | u8 the number of body spheres |
| 0x28 | the spheres |

**Rig**, 12 bytes: u32 offsets of the bones' parents (i16: -1 the scene, -2 the root, -3 - n the opponent's bone n), of the objects'
bones (i16, negative: none) and of the objects' positions on them (packed). A move may change rigs, to put a sword in the
other hand.

A thrown fighter's root hangs on a bone of the thrower's until the script changes rigs. Their clips are played against the
thrower's own (command 38), so both are in the thrower's space: they stand at the thrower's root with the thrower's heading.

**Spheres**, 4 bytes: u8 kind, i8 place (above 0 a bone; -1 the first object, -2 the second), i16 radius. Four lists: the
body's (kind 1), which keep the fighters apart; 4 bytes with the counts of the next two (u8 at 0 and 2); the upper (2) and the
lower body (3), which are hit; and those that hit (4), which have no count. One on a hidden object is off.

**Packed**: three signed 10-bit numbers from bit 0, times 4.

**Pose**, 8 bytes a bone from bone 1: packed angles, then a packed position from its parent. The rotation is
Ry(-y) * Rx(x) * Rz(z). Bones on the root give it their x and z.

**Script**, 16-bit words, 30 ticks a second. With bit 15 it is a wait: 0x8000 until a tick, 0x8001 for some ticks, 0x8002 the
same unless the pose is reached, 0x80ff the end. Else bits 0-9 are the operation and 10-15 a variant; those the clips need:

| Operation | Effect |
|---|---|
| 0x00, 0x21 | blend to a pose in some ticks (0x21: with a speed and an acceleration) |
| 0x01 | change rig |
| 0x02, 0x36, 0x37 | jump, call, return |
| 0x03 | go on as another action |
| 0x05 to 0x20 | set, add, mask, clear and flip the five words of flags |
| 0x1b | repeat |
| 0x26 to 0x29 | blend some bones at a speed of their own |
| 0x19, 0x3a, 0x3b, 0x3f to 0x42, 0x5b | walk, dash |
| 0x1a, 0x3c, 0x3d, 0x43 to 0x45 | jump: gravity, speed, direction |
| 0x31 to 0x35 | jump if a flag is set ; in the third word (0x33) bits 0xc say that the attack hit, 0x30 that it was blocked |
| 0x46 | keep a bone in its place, as blends to a pose go; walks and dashes still move it |
| 0x49, 0x4b | turn |
| 0x4e to 0x50, 0x5f | name the spheres that hit from now on: 2, 6, 10 or 14 bytes, 0xfe or 0xff the end. From 0x80 on it is sphere 0xfd - byte, and also hits an opponent who is down |
| 0x57, 0x58 | the angle and the damage of the hits: a place in the fighter's table |
| 0x5c | play a sound of the `_F` bank |
| 0x5d | the sound of that bank when a blow hits; with a mode other than 0, when a projectile does |
| 0x5e | launch, from a bone, a projectile of the fighter's table (below) |
| 0x60 | take damage from a throw: a place in the table at 0x801b3b18 |
| 0x6a, 0x6b | show or hide an object |

## Hits

The spheres named hit once between them (0x801764b4; a hit empties the list), until the script names spheres again, or none, or another
action starts. The
damage (0x801759b4) is a byte of the fighter's table (addresses at 0x801b3b2c) * k / 128: k is 128, 192 from behind, 144 for an
opponent in a state not decoded, and 8 more (192 at most) with the attacker's gauge full. Health is an i32 a fighter at
0x8019a0b8.

The fourth word of flags (operations 0x08, 0x0d, 0x12, 0x17 and 0x1f) says what a hit does:

| Flag | Effect |
|---|---|
| 0x80 | a blocked hit gives the opponent an action of its own |
| 0x200 | staggers from 20 of damage on, not 61 |
| 0x800 | holds: the opponent goes on with an action of the last map |
| 0x1000, 0x2000, 0x200000, 0x400000 | kinds of fall |
| 0x8000 | a blocked hit still takes 1/128 of the health left, 1 at least |
| 0x10000, 0x20000 | goes through a standing guard; through a crouching one |
| 0x800000, 0x1000000 | never, always the reaction of a hit on the lower body |
| 0x2000000, 0x4000000 | never, always staggers |
| 0x8000000, 0x10000000 | always, never the reaction of a hit above 512 |
| 0x80000000 | does not push |

## Projectiles

The table at 0x801b3770 has an address a fighter, of records of 36 bytes. Flames and sparks are such too: one is launched each
tick and stays where it is for two.

| Offset | Content |
|---|---|
| 0x00 | u16: bits 0-4 the sprite; 0x8000 hits nobody; 0x2000, 0x4000 not decoded |
| 0x02 | i16 ticks it lasts |
| 0x04, 0x06, 0x08 | i16 speed ahead, speed down, turn |
| 0x0a | i16 its size, a sprite's width |
| 0x0c | i16 who guards against it: 1 standing, 2 crouching, 3 both |
| 0x0e, 0x10 | i16 damage; what it does to who is hit (1 falls; the others are not decoded) |
| 0x14, 0x18, 0x1c | i32 where it starts, from the bone: to the side, down, back |
| 0x20 | i32 the radius of what hits |

Their sprites: the table at 0x8019e304 has an address a fighter, of records of 36 bytes: u8 1 to add its light; at 4 four u16, the
palette's and the texture page's place in video memory; at 16 two u16, the width and height less one; then u8 pairs, the
corner of each of 8 frames.

## Commands

The slots of the commands' map (0x80161fec). The buttons are light weapon, heavy weapon, light kick, heavy kick:

| Slot | Command |
|---|---|
| 0 to 7 | the four buttons, each near the opponent, then far |
| 8 to 15 | the same, crouching |
| 16 to 23 | the four buttons in the air, each in a jump straight up, then in one forward or back |
| 24 to 27 | the four buttons in a dash |
| 28, 30 | a weapon, a kick with the opponent behind; 32, 34 crouching |
| 36, 37 | on an opponent who is down: with a light and with a heavy button |
| 38, 39 | throw: 39 with the heavy kick |
| 42 on | specials: 42 needs little health left, 43 a full gauge |
| 74 on | the same in the air |

## Hair and cloth

The executable's table at 0x8019a790 has two addresses a fighter: a list of bone numbers, and 24-byte records (i16 rotation
x y z, 0; the point on the bone x y z, 0; the object's place x y z, 0). Bone numbers past the skeleton are earlier records:
a chain. A record's rotation is from the first bone of the list. The game swings them (0x80167ff4).

## Arenas

`X_B.TIM` is a strip of 512x128 cut in two halves, one above the other. The game scrolls it 3584 pixels a turn: it repeats 7
times. The table at 0x80151100 has 0x2c bytes an arena: colours (4 bytes each) of the sky above, a gradient, the strip's
back, a gradient and the ground; then their heights in pixels (`arena.rs`).

## Sounds (`audio.rs`)

**`.TVB`**: 256 u32 offsets of samples (from 0x800), 256 u32 envelopes (the sound chip's ADSR), then ADPCM.

**`.TSQ`**: a table of a u16 priority and a u16 offset for each sound, up to the first script. With priority 0 it is a tune: 24
channels of the same table. A script runs at 60 ticks a second:

| Byte | Effect |
|---|---|
| 0x00 to 0x7f | wait |
| 0x80 to 0xdf | play a note: 12 an octave, from pitch 0x100 |
| 0xe0, 0xe1, 0xe2 | volume; left and right; sample |
| 0xe4, 0xe5 | pitch; play at a pitch |
| 0xf0 | fade out |
| 0xf8 | jump |
| other from 0xf2 | end |
