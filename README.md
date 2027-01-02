# ok_toshinden2_converter

Converts your own Battle Arena Toshinden 2 disc (PlayStation, USA, SLUS-00220) into a pack of its fighters, moves, arenas,
pictures, sounds, music and movie in modern formats (glTF, PNG, WAV, FLAC, AVI), for OpenKumite (an open-source 3D fighting
game engine, a separate project), with an offline HTML5 gallery to look at them.

> **Unofficial.** ok_toshinden2_converter is not affiliated with, endorsed or sponsored by the game's developers or
> publishers. Battle Arena Toshinden is a trademark of its owner. This repository contains no game data: you need your own
> legally obtained disc, which the converter reads on your computer. Do not ask for, or share, game files here.

## Use

```sh
cargo run --release -- gallery "Battle Arena Toshinden 2 (USA).zip" out   # the pack and its gallery, about 1 GB
cargo run --release -- pack DISC out                                      # the pack alone
cargo run --release -- gallery out                                        # the gallery of a pack made before
```

Then open `out/index.html` with a double-click: it needs no server. The gallery's movie needs
[FFmpeg](https://ffmpeg.org) with H.264 (libx264) and AAC; the pack needs nothing.

DISC is any image `ok_converter_common` reads that keeps whole sectors and the CD audio: `.cue` / `.bin`, `.chd`, or one in
a `.zip` or `.7z`. The output folder is emptied first; one that holds anything but a finished pack of this game is refused.

## The pack

| Path | Content |
|---|---|
| `manifest.json` | `{"pack": "toshinden2", "format", "source", "fingerprint", ...}` and the lists of what follows, written last |
| `models/fighters/<id>.glb` | a fighter: its skeleton, every move as a clip, 4 costumes (`KHR_materials_variants`) |
| `models/shadows/<id>.glb` | the black shape the game projects onto the floor as the fighter's shadow |
| `models/arenas/<id>.glb` | an arena in its sky |
| `models/select/<id>.glb` | a bust of the character select screen |
| `textures` | PNG: costumes, arenas and their backdrops, busts, and the disc's effect and menu sheets |
| `sounds/<bank>` | effects, voices and short tunes, WAV |
| `music` | the CD audio and the endings' sound, FLAC |
| `movies` | the opening: its pictures as Motion-JPEG AVI, its sound as FLAC |
| `disc` | the disc's own files as they are, its program among them, for a player that runs the program |

The USA disc gives 15 fighters with 3,447 clips, 16 arenas, 15 busts, 75 sheets, 619 sounds, 17 tracks, 15 endings, a
movie and 276 files of its own. The fields are in [src/pack.rs](src/pack.rs), the disc's formats in [docs/FORMATS.md](docs/FORMATS.md).

1 unit is 330 of the game's; clips run at 30 frames a second. A clip's `extras` hold `loopStart` (seconds, where it repeats
from) and `sounds` (`[frame, id]`, ids of the bank `<id>_f`). An attack's also hold `attacks`: from frame `from` to the one
before `to`, the `spheres` hit, once between them, for `damage`; with `ground` also an opponent who is down; with `same` it goes on
from the attack before, whose spheres do not hit again. The spheres are in the scene's `extras.spheres`, as `[node, radius]`:
`attack`, the `upper` and `lower` body that they hit, and `body`, which keeps fighters apart. A thrown fighter's clip has
`harm` (`[frame, damage]`) and moves as seen from its thrower's root: play both from one place. A fighter's `health` and `commands` (the clip of each command) are in the manifest. A move that goes on
in another way once it hits has a second clip, whose entry `follows` `[clip, frame]`: that clip, from that frame on. `flags`,
`angle` and the commands are explained in [docs/FORMATS.md](docs/FORMATS.md). A material's `extras.psxBlend` is the
console's blending, as glTF only has one kind. `extras.psxAmbient` marks the faces that no light reaches, only
its surroundings: their normals have no length on the disc.

The pack is the same bytes with any number of threads. Float maths beyond the basic operations goes through a pinned
`libm`, so that it is the same on every platform too.

## As a library

For a pak builder (`ok_*_pak_builder`), without this crate's command line:

```toml
ok_toshinden2_converter = { git = "https://github.com/openkumite/ok_toshinden2_converter", branch = "main" }
```

```rust
pack::convert(&ctx, &disc)?; // ok_converter_common's io::Ctx and disc::Disc, opened whole: the music is on its audio tracks
```

It writes through `ok_converter_common::io::Vfs`, starts no thread when `Ctx::jobs` is 1, and compiles for
`wasm32-unknown-unknown`.

## Not done yet

- The times a fighter cannot be hit, cancels, the inputs of specials, AI, cameras and rules: not in the pack.
- Moves in the air begin 2 m up in their clips, as at the top of a jump.
- Clips are played without an opponent: what a move only does near one, or when it is blocked, is not in them.
- Moves have no names in the files read so far: clips are numbered, and labelled by what the game uses their slot for.
- Hair and cloth hang at their resting angle; in the game they swing.
- Arenas do not move, and the effects of special moves are only pictures.
- Sounds have no console reverb. Tunes that repeat are cut after 150 seconds.
- Vertex colours in arenas go above 1, as the console brightens textures; strict glTF validators report it, and clamping
  would darken the arenas.
- Other releases of the game (Japan, Europe, arcade, PC).

## Checks

`sh check.sh` runs formatting, clippy, the tests and `cargo deny`; the git hooks and CI run it. The library has no
`unsafe`, and clippy denies `unwrap`, `expect` and `panic!` in it: the disc is untrusted data. The tests that need the disc
do nothing without it:

```sh
TOSHINDEN2_DISC="/path/to/game.cue" sh check.sh   # also: the whole disc, 1 thread and 4, and damaged files
```

## Releases

A tag `vX.Y.Z` (Cargo.toml's version) publishes a release: `toshinden2_convert` for Linux (amd64, arm64), Windows and macOS
(universal), with SHA256SUMS (`.github/workflows/release.yml`).

## License

MIT ([LICENSE](LICENSE)). `gallery/three/three.js` is [three.js](https://threejs.org) 0.188 with its GLTFLoader and
OrbitControls, bundled by esbuild, MIT ([its licence](gallery/three/LICENSE)). The repository contains no data from Battle
Arena Toshinden 2.
