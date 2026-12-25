//! Made-up media for tests.
use crate::{Cancel, Program, ffmpeg};
use std::fs;
use std::path::Path;

/// A path as one word for ff().
pub fn q(p: &Path) -> String {
    p.to_string_lossy().replace(' ', "\u{1}")
}

/// Runs FFmpeg with arguments separated by blanks.
pub fn ff(args: &str) {
    let mut c = ffmpeg(false).unwrap();
    c.arg("-y").args(args.split_whitespace().map(|a| a.replace('\u{1}', " ")));
    Program::start(c, &Cancel::new()).unwrap().output().unwrap_or_else(|e| panic!("{args}: {e}"));
}

/// Filters that make pictures showing their own number: 4 x 4 fields, black or white, one for each bit.
pub fn numbered(fps: &str, frames: u32, w: u32, h: u32) -> String {
    format!(
        "nullsrc=s=64x64:r={fps},trim=end_frame={frames},format=yuv420p,geq=lum='if(mod(floor(N/pow(2,floor(X/16)\
         +4*floor(Y/16))),2),235,16)':cb=128:cr=128,scale={w}:{h}:flags=neighbor,setsar=1"
    )
}

/// The number in such a picture, given its brightness plane.
pub fn number(luma: &[u8], w: u32, h: u32) -> i64 {
    (0..16)
        .filter(|b| {
            let (x, y) = ((b % 4 * 2 + 1) * w / 8, (b / 4 * 2 + 1) * h / 8);
            luma[(y * w + x) as usize] > 125
        })
        .map(|b| 1 << b)
        .sum()
}

/// Notes in a JPEG that it has to be turned (Exif orientation).
pub fn turn_jpeg(path: &Path, orientation: u8) {
    let mut j = fs::read(path).unwrap();
    let mut exif = b"\xff\xe1\x00\x22Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0".to_vec();
    exif.extend([orientation, 0, 0, 0, 0, 0, 0]);
    j.splice(2..2, exif);
    fs::write(path, j).unwrap();
}
