//! The gallery in a pack's folder: `index.html`, opened with a double-click. A page opened from disk may not fetch files,
//! so each model has a script beside it with the same data; browsers cannot play the AVI, so ffmpeg makes an MP4.
use anyhow::{Context, Result, ensure};
use ok_converter_common::io::{StdFs, Vfs, print_line};
use ok_toshinden2_converter::pack;
use serde_json::Value;
use std::process::{Command, Stdio};

pub fn write(fs: &StdFs) -> Result<()> {
    let m = pack::manifest(fs).with_context(|| format!("{} holds no pack of this game", fs.0.display()))?;
    ensure!(m.get("format") == Some(&pack::FORMAT.into()), "the pack is of another version: make it again");
    for (name, contents) in [
        ("index.html", include_str!("../gallery/index.html")),
        ("gallery.js", include_str!("../gallery/gallery.js")),
        ("three.js", include_str!("../gallery/three/three.js")),
        ("catalog.js", &format!("window.BAT2={m};\n")),
    ] {
        fs.write(name, contents.as_bytes())?;
    }
    let files = |list: &str, key: &str| -> Vec<String> {
        let list = m.get(list).and_then(Value::as_array).into_iter().flatten();
        list.filter_map(|e| Some(e.get(key)?.as_str()?.to_string())).collect()
    };
    for file in ["fighters", "shadows", "arenas", "select"].iter().flat_map(|l| files(l, "file")) {
        fs.write(&format!("{file}.js"), format!("BAT2_GLB({file:?},\"{}\")", base64(&fs.read(&file)?)).as_bytes())?;
    }
    for (avi, sound) in files("movies", "file").iter().zip(files("movies", "sound")) {
        movie(fs, avi, &sound)?;
    }
    print_line(&format!("[toshinden2] gallery: {}", fs.path("index.html").display()));
    Ok(())
}

fn movie(fs: &StdFs, avi: &str, sound: &str) -> Result<()> {
    let (mp4, part) = (avi.replace(".avi", ".mp4"), avi.replace(".avi", ".part.mp4"));
    if fs.exists(&mp4) {
        return Ok(());
    }
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i"])
        .arg(fs.path(avi))
        .arg("-i")
        .arg(fs.path(sound))
        // JPEG pictures are full range, browsers expect TV range
        .args(["-vf", "scale=out_range=tv,format=yuv420p", "-c:v", "libx264", "-crf", "14", "-preset", "medium"])
        .args(["-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"])
        .arg(fs.path(&part))
        .stdout(Stdio::null())
        .output()
        .context("the gallery's movie needs ffmpeg with H.264 (libx264) and AAC: cannot start it")?;
    ensure!(out.status.success(), "ffmpeg failed on {avi}: {}", String::from_utf8_lossy(&out.stderr));
    std::fs::rename(fs.path(&part), fs.path(&mp4))?;
    Ok(())
}

fn base64(d: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(d.len().div_ceil(3) * 4);
    for c in d.chunks(3) {
        let n = c.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - c.len()));
        for i in 0..4 {
            let digit = SET.get((n >> (18 - 6 * i) & 63) as usize).filter(|_| i <= c.len());
            out.push(digit.map_or('=', |b| char::from(*b)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_padding() {
        assert_eq!(["", "f", "fo", "foo"].map(|s| super::base64(s.as_bytes())), ["", "Zg==", "Zm8=", "Zm9v"]);
    }
}
