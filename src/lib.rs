//! Battle Arena Toshinden 2 (PlayStation, USA, SLUS-00220) converted into a pack: the disc's files (`disc`), models
//! (`tmd`) and textures (`vram`), fighters (`fighter`) with their moves (`anim`), the arenas and select screen (`arena`),
//! pictures (`pictures`) and sounds (`audio`), written as GLB (`gltf`), PNG, WAV, FLAC and AVI through
//! `ok_converter_common::io::Vfs` (`pack`); `main` is the command line. The formats: docs/FORMATS.md.
//!
//! The disc is untrusted: a read outside the data is an error, never a panic.

pub mod anim;
pub mod arena;
pub mod audio;
pub mod bytes;
pub mod disc;
pub mod fighter;
pub mod gltf;
pub mod math;
pub mod pack;
pub mod pictures;
pub mod tmd;
pub mod vram;
