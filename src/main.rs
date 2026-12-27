//! `toshinden2_convert pack DISC PACK`: the pack (pack.rs) of the disc image DISC (.cue/.bin, .chd, or one in an archive)
//! into the folder PACK (emptied first).
//! `toshinden2_convert gallery DISC PACK`: the pack, and the gallery in it (gallery.rs); `gallery PACK`: the gallery alone.

mod gallery;

use anyhow::{Result, bail};
use ok_converter_common::disc::Disc;
use ok_converter_common::io::{Ctx, StdFs, Vfs, print_line};
use ok_toshinden2_converter::pack;
use std::path::Path;

const USAGE: &str = "usage: toshinden2_convert gallery DISC PACK    the pack, and a gallery to open in a browser
       toshinden2_convert gallery PACK         the gallery of a pack made before
       toshinden2_convert pack DISC PACK";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let r = match args.as_slice() {
        ["pack", disc, out] => pack_main(disc, out),
        ["gallery", disc, out] => pack_main(disc, out).and_then(|()| gallery::write(&StdFs(out.into()))),
        ["gallery", out] => gallery::write(&StdFs(out.into())),
        _ => Err(anyhow::anyhow!(USAGE)),
    };
    if let Err(e) = r {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

fn pack_main(disc: &str, out: &str) -> Result<()> {
    let fs = StdFs(out.into());
    // the conversion empties the folder: only one that is empty already or holds a pack
    if fs.0.is_file() || !fs.list("")?.is_empty() && pack::manifest(&fs).is_none() {
        bail!("{out} is not empty and holds no finished pack of this game: name a new folder, or empty it yourself");
    }
    let disc = Disc::open_path(Path::new(disc))?;
    let jobs = std::thread::available_parallelism().map_or(1, |n| n.get());
    pack::convert(&Ctx { out: &fs, log: &print_line, jobs }, &disc)?;
    Ok(())
}
