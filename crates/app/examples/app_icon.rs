//! Writes the icons Windows shows, assets/q-edit.ico and assets/project.ico, from the svg files in assets:
//! `cargo run -p q-edit --example app_icon`
//!
//! `... --example app_icon -- preview PICTURE.png FILE.svg ...` shows drawings at all sizes, on a dark and on a light
//! background, the small sizes also enlarged.

mod draw;

use std::fs;
use std::path::Path;

use draw::{Canvas, raster, repo};
use resvg::tiny_skia::Pixmap;

const SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.split_first() {
        Some((what, rest)) if what == "preview" && rest.len() > 1 => preview(Path::new(&rest[0]), &rest[1..]),
        None => {
            write_ico(&repo("assets/logo.svg"), &repo("assets/q-edit.ico"));
            write_ico(&repo("assets/project.svg"), &repo("assets/project.ico"));
        }
        _ => eprintln!("Use it without arguments, or with: preview PICTURE.png FILE.svg ..."),
    }
}

/// `file` at this size. Up to 48 pixels it comes from small/NAME-16, -20 or -24.svg, simpler drawings that fill whole
/// pixels at their own size and at twice that.
fn picture(file: &Path, size: u32) -> Pixmap {
    let grid = match size {
        16 | 32 => 16,
        20 | 40 => 20,
        24 | 48 => 24,
        _ => 0,
    };
    let name = file.file_stem().expect("a file").to_string_lossy();
    let small = file.with_file_name(format!("small/{name}-{grid}.svg"));
    let svg = fs::read_to_string(if small.exists() { &small } else { file }).expect("the drawing");
    raster(&svg, size)
}

fn write_ico(drawing: &Path, target: &Path) {
    // the largest as PNG, the others uncompressed: every version of Windows and all tools can read that
    let pictures = SIZES.map(|size| {
        let map = picture(drawing, size);
        (size, if size == 256 { map.encode_png().expect("a png") } else { bitmap(map) })
    });
    let mut file = Vec::new();
    for word in [0, 1, SIZES.len() as u16] {
        file.extend(word.to_le_bytes());
    }
    let mut at = 6 + 16 * SIZES.len() as u32;
    for (size, data) in &pictures {
        file.extend([*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]); // 256 is written as 0
        file.extend((data.len() as u32).to_le_bytes());
        file.extend(at.to_le_bytes());
        at += data.len() as u32;
    }
    pictures.iter().for_each(|(_, data)| file.extend(data));
    fs::write(target, &file).expect("the icon is written");
    println!("wrote {} ({} kB)", target.file_name().unwrap_or_default().to_string_lossy(), file.len() / 1024);
}

/// A picture the way icon files keep it: header, rows from the bottom up in BGRA, and an empty mask.
fn bitmap(map: Pixmap) -> Vec<u8> {
    let size = map.width();
    let mask = size.div_ceil(32) * 4 * size;
    let mut data = Vec::new();
    for value in [40, size, size * 2, 1 | 32 << 16, 0, size * size * 4 + mask, 0, 0, 0, 0] {
        data.extend(value.to_le_bytes());
    }
    let rgba = map.take_demultiplied();
    for row in rgba.chunks(size as usize * 4).rev() {
        data.extend(row.chunks(4).flat_map(|p| [p[2], p[1], p[0], p[3]]));
    }
    data.resize(data.len() + mask as usize, 0);
    data
}

fn preview(target: &Path, files: &[String]) {
    const SIDE: f32 = 740.0;
    const ROW: f32 = 276.0;
    let mut sheet = Canvas::new(SIDE as u32 * 2, files.len() as u32 * ROW as u32);
    for (i, file) in files.iter().map(Path::new).enumerate() {
        for (side, ground) in ["#202020", "#F3F3F3"].into_iter().enumerate() {
            let (left, y) = (side as f32 * SIDE, i as f32 * ROW);
            sheet.block(left, y, SIDE, ROW, 0.0, ground);
            sheet.put(&picture(file, 256), left + 10.0, y + 10.0, 1.0);
            let mut x = left + 290.0;
            for (size, zoom) in [(16, 8.0), (20, 6.0), (24, 5.0)] {
                sheet.put(&picture(file, size), x, y + 10.0, zoom);
                x += size as f32 * zoom + 16.0;
            }
            x = left + 290.0;
            for size in [16, 20, 24, 32, 40, 48, 64, 128] {
                let (x_at, y_at) = if size == 128 { (left + 610.0, y + 140.0) } else { (x, y + 160.0) };
                sheet.put(&picture(file, size), x_at, y_at, 1.0);
                x += size as f32 + 12.0;
            }
        }
    }
    sheet.save(target);
}
